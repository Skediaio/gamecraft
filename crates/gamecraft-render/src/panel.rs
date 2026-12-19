//! A panel of rows drawn over the frame beside the world: a title, headings, lines, rows
//! that take a click, tiles (a square picture with its name under it), chips and the journal
//! line of the game master's screen. It is data:
//! whoever shows the panel (the game master's mode of the window, `gamecraft-gm`) lays it out
//! in pixels without egui, estimating every text's width as [`text_w`] does, and hit-tests the
//! same rectangles ([`PanelFrame::hit`]); [`paint`] draws exactly those under the [`Theme`],
//! with the fonts of the interface, within the rectangles it is given (a text that is wider
//! than its row is cut with an ellipsis, never shrunk). Unlike a menu it does not dim or cover
//! the picture: the world stays in view and takes the clicks beside it.
//!
//! A panel whose `title` is empty is a **strip**: the top strip and the bottom band of the
//! screen, square, with no title band, whose rows lie anywhere in it (segments side by side,
//! chips from the left, the take-back chips from the right).
//!
//! The **controls** of the inspector and the world panel (`docs/design/game-master-ui.md`, §4)
//! are rows of the kind [`PanelRowKind::Control`]: a slider, a segmented control, a button, a
//! text field, a dial with a slider beside it, or a readout, and the one the keys act on wears
//! the focus ring. A control's parts (a slider's track, a segment, a button, a field, a dial)
//! are placed by the functions here from the row's rectangle alone, with the same estimate of
//! a text's width, so the mode, which has no painter, hit-tests the very rectangles
//! [`paint`] draws; how many lines a row is, [`control_lines`] says, and whoever lays the panel
//! out gives it that height.

use crate::inventory::{Area, color32, text_at, text_right_cut, title_at};
use crate::theme::Theme;
use gamecraft_project::palette::{Chrome, Role};

/// The colours of the words where the palette gives none (those of the menus).
const TEXT: [f64; 4] = [0.925, 0.91, 0.878, 1.0];
const DIM: [f64; 4] = [0.627, 0.62, 0.588, 1.0];
/// How opaque the panel is over the world.
const PANEL_ALPHA: f32 = 0.88;
/// A tile: its name under the picture, and the picture inset in the tile's width, in capitals.
const TILE_NAME: f32 = 1.4;
const TILE_INSET: f32 = 0.2;
/// The stroke of a tile's glyph, in capitals.
const GLYPH_STROKE: f32 = 0.14;
/// How wide a character of text is, in capitals, as the layout estimates it without a font: a
/// little over a proportional font's average, so a text rarely meets its row's cut.
pub const CHAR_CAPS: f32 = 0.78;
/// A chip's key frame: how tall it is, in capitals (the HUD's prompt draws its key so), how
/// much room its text has on each side, and the gap between it and the verb.
const KEY_FRAME: f32 = 1.9;
const KEY_PAD: f32 = 0.25;
const KEY_GAP: f32 = 0.6;
const KEY_STROKE: f32 = 1.5;
/// A row's padding, in capitals, and the insets of a chip's words: the gap before its note
/// and what stays free at its right, as shares of that padding. [`chip_w`] counts the same,
/// so a chip laid out by it is never cut.
const ROW_PAD: f32 = 0.7;
const CHIP_NOTE_GAP: f32 = 0.5;
const CHIP_RIGHT_INSET: f32 = 0.6;
/// A line of a control row, in capitals ([`control_lines`] counts them): the row's height is
/// this times its lines.
pub const CONTROL_LINE: f32 = 2.0;
/// A dial's row is this many lines tall: the dial beside its label, the value over a slider.
pub const DIAL_LINES: usize = 3;
/// The least width, in capitals, a slider's track or a field has to have to lie beside its
/// label; under it the control takes a line of its own under the label.
pub const MIN_BESIDE: f32 = 4.0;
/// Room at the ends of a control row, inside a segment, a button and a field, in capitals; the
/// gaps between a label, its control and its value.
const ROW_END: f32 = 0.15;
const BOX_PAD: f32 = 0.5;
const SEGMENT_PAD: f32 = 0.25;
const GAP: f32 = 0.7;
/// How tall a slider's track is and its knob's diameter, in capitals, and by how much the knob
/// grows while it is dragged.
const TRACK: f32 = 0.28;
/// A step's boxes, in capitals: a square apiece.
const STEP_SIDE: f32 = 1.8;
const KNOB: f32 = 1.1;
const DRAGGED: f32 = 1.25;
/// The strokes: a frame, the focus ring, a caret, a dial's arrow.
const FRAME: f32 = 1.0;
const RING: f32 = 1.5;
const CARET: f32 = 1.2;
/// The focus ring's colour: white, a shape and not a role, so it reads under every palette.
const FOCUS: [f64; 4] = [1.0, 1.0, 1.0, 1.0];

/// What a row of a panel is.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelRowKind {
    /// The name of a group over its rows.
    Heading,
    /// Words; a click does nothing.
    Line,
    /// A field that is typed into (a search): framed.
    Field,
    /// A row that takes a click; `chosen` marks the one in use.
    Choice {
        /// Whether it is the one chosen.
        chosen: bool,
    },
    /// A chip: a key in a frame and a verb, as the HUD's prompt draws a key; `key` empty: no
    /// frame, the verb alone (an action nothing is bound to). `dim`: nothing would come of
    /// it now (a take-back chip with nothing to take back). `click`: a click is the key's
    /// command; a chip that only says what a mouse button does takes none.
    Chip {
        /// The key as the host binds the action (`Ctrl+D`, `H`); empty for none.
        key: String,
        /// Whether it is dim: there is nothing it would do now.
        dim: bool,
        /// Whether a click is the key's command.
        click: bool,
    },
    /// A chip lit as its row's choice (the order bar's: the order, how, the shape): drawn as
    /// a chip in the `objective` role, its plate filled; a click is the key's command when
    /// `click` is set.
    Chosen {
        /// The key as the host binds the action (`Ctrl+D`, `H`); empty for none.
        key: String,
        /// Whether a click is the key's command.
        click: bool,
    },
    /// A tile of the catalog: a square picture (the image at `image`, a path inside a pack's
    /// `assets/` as the renderer was handed it; empty, or not handed over: the line drawing of
    /// `glyph` in the accent colour) with the row's words under it and its detail in a corner.
    /// A click takes the tile; `chosen` marks the one in use.
    Tile {
        /// The picture's path; empty until there is one.
        image: String,
        /// What it draws until then.
        glyph: TileGlyph,
        /// Whether it is the one chosen.
        chosen: bool,
    },
    /// A refusal in the `warning` role: why a place cannot be taken or an order cannot be
    /// given (the cursor card's lines). The words of a line in that colour, its detail dim; a
    /// click does nothing.
    Warning,
    /// The journal line: `head`, the tick and the command, in the dim colour, then `text`,
    /// what it was, in the colour of the words; `warning`: a refusal, in the `warning` role.
    /// The whole is drawn with `alpha` (0 to 1) as it fades.
    Journal {
        /// The tick and the command: `T4120 · gm.order · `.
        head: String,
        /// Whether it is a refusal.
        warning: bool,
        /// How opaque it is, 0 to 1.
        alpha: f32,
    },
    /// A control of the inspector or the world panel; `focused`: the one the keys act on,
    /// which wears the focus ring.
    Control {
        /// Whether the keys act on it.
        focused: bool,
        /// What it is drawn as.
        control: Control,
    },
}

/// What a control row is drawn as ([`PanelRowKind::Control`]). The row's `text` is the
/// control's label and its `detail` its value: a slider's, a dial's slider's, the caption of a
/// segmented control (what it is when no segment is lit), a button's word, a field's text.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// A label and its value; nothing to click.
    Readout,
    /// A slider: `share` says where its knob is on its track, 0 to 1; `drag`: the pointer
    /// holds it, and the knob follows the pointer (the value shown is where it is then).
    Slider { share: f32, drag: bool },
    /// One segment per choice, its word; `lit` the one in use, `None` when none is (the
    /// selection differs, or the value is not among the choices: the caption says what it is).
    Segmented {
        /// The segments' words, from the left.
        segments: Vec<String>,
        /// The segment in use.
        lit: Option<usize>,
    },
    /// A number with no known bounds: two boxes, `−` and `+`, each a step ([`step_boxes`]);
    /// the row's `detail` is its value.
    Step,
    /// A button; the row's `detail` is its word.
    Button,
    /// A text field; the row's `detail` is its text, and `caret` where it is typed into, as a
    /// number of characters from the start (`None`: it is not being edited).
    Field { caret: Option<usize> },
    /// A dial the pointer turns (`deg`, clockwise from north), with a slider beside it whose
    /// knob is at `share` (of 0 to 1); `drag` and `sliding` say the pointer holds each.
    Dial {
        /// Where the arrow points, degrees clockwise from north.
        deg: f32,
        /// The pointer is turning the dial.
        drag: bool,
        /// Where the slider's knob is, 0 to 1.
        share: f32,
        /// The pointer holds the slider's knob.
        sliding: bool,
    },
}

impl Control {
    /// Whether a click on the control is the control's (a readout only says something).
    pub fn takes_click(&self) -> bool {
        !matches!(self, Control::Readout)
    }

    /// Whether the keys act on it (the focus ring comes to it): the same, a readout excepted.
    pub fn takes_focus(&self) -> bool {
        self.takes_click()
    }
}

/// What a tile draws until the prefab's picture is there: a line drawing of the engine's
/// own, of the catalog group the prefab belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileGlyph {
    /// A vehicle: a body on two wheels.
    Vehicle,
    /// A character: a head, a body, arms and legs.
    Figure,
    /// An item: a crate with a cross.
    Crate,
    /// An object: a cube.
    Cube,
    /// A light: a bulb on a stand.
    Lamp,
    /// A zone: a flag.
    Flag,
    /// Anything else: a ring with a dot.
    Dot,
}

/// One row of a panel, placed.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelRow {
    /// What the row names, for whoever hit-tests it.
    pub id: String,
    /// Where it is, pixels.
    pub area: Area,
    /// Its words, from the left.
    pub text: String,
    /// A short note at its right edge (a count, a size); may be empty.
    pub detail: String,
    /// What it is.
    pub kind: PanelRowKind,
}

/// One panel, placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    /// The whole panel, pixels.
    pub area: Area,
    /// Its title; empty for a strip.
    pub title: String,
    /// The height of the capitals of its rows, pixels.
    pub caps: f32,
    /// Its rows, from the top.
    pub rows: Vec<PanelRow>,
}

/// The panels to draw over a frame, with the pointer for the rows to light.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelFrame {
    /// The panels, the last on top.
    pub panels: Vec<Panel>,
    /// The pointer, pixels of the same picture; `None` when it is not over the window.
    pub pointer: Option<[f32; 2]>,
}

impl PanelFrame {
    /// Whether the point is on a panel: a click there is the panel's, not the world's.
    pub fn covers(&self, at: [f32; 2]) -> bool {
        self.panels.iter().any(|p| p.area.contains(at))
    }

    /// The row that takes a click at the point, if one does (the top-most panel's): a
    /// choice, or a chip whose click is its key's.
    pub fn hit(&self, at: [f32; 2]) -> Option<&PanelRow> {
        let panel = self.panels.iter().rev().find(|p| p.area.contains(at))?;
        panel
            .rows
            .iter()
            .find(|row| row.takes_click() && row.area.contains(at))
    }

    /// The row of an id, for a test.
    pub fn row(&self, id: &str) -> Option<&PanelRow> {
        self.panels
            .iter()
            .flat_map(|p| p.rows.iter())
            .find(|row| row.id == id)
    }

    /// The paths of the pictures the tiles show, each once: what the renderer hands its
    /// interface as textures ([`paint`] is given them back by path).
    pub fn images(&self) -> Vec<String> {
        let mut paths: Vec<String> = Vec::new();
        for row in self.panels.iter().flat_map(|p| p.rows.iter()) {
            if let PanelRowKind::Tile { image, .. } = &row.kind
                && !image.is_empty()
                && !paths.contains(image)
            {
                paths.push(image.clone());
            }
        }
        paths
    }
}

impl PanelRow {
    /// Whether a click on the row is the row's.
    pub fn takes_click(&self) -> bool {
        match &self.kind {
            PanelRowKind::Choice { .. }
            | PanelRowKind::Tile { .. }
            | PanelRowKind::Chip { click: true, .. }
            | PanelRowKind::Chosen { click: true, .. } => true,
            PanelRowKind::Heading
            | PanelRowKind::Line
            | PanelRowKind::Warning
            | PanelRowKind::Field
            | PanelRowKind::Chip { .. }
            | PanelRowKind::Chosen { .. }
            | PanelRowKind::Journal { .. } => false,
            PanelRowKind::Control { control, .. } => control.takes_click(),
        }
    }
}

// ---- the geometry of a control row ----
//
// The mode lays a panel out without a painter and hit-tests it; the painter draws it. Both
// take a control's parts from these functions, so they agree to the pixel. A control row is
// [`CONTROL_LINE`] capitals a line; its first line has the label at the left and the value at
// the right, a control that fits between them, and one that does not takes the lines under
// the label.

/// How much wider than its estimate ([`text_w`]) a control gives a word: the font draws some
/// words a little wider than the estimate, and a word drawn at exactly its estimate was cut to
/// an ellipsis for a hair's breadth (the inspector at 960 x 540, 2026-12-18).
const LAY_SLACK: f32 = 1.12;

/// A word's width as a control lays it out: the estimate with its margin ([`LAY_SLACK`]), so
/// that what is drawn where it was meant to fit is never cut.
pub fn laid_w(text: &str, caps: f32) -> f32 {
    text_w(text, caps) * LAY_SLACK
}

/// How much of the first line of a control row its label may take, by what sits at its
/// right: whole beside a slider's value, a button or a field (cut only where it alone is
/// wider than the row); three quarters beside a segmented control's caption, which only
/// repeats its lit segment; half beside a readout's value or a dial's, which say what the
/// row is about.
fn label_share(control: &Control) -> f32 {
    match control {
        Control::Slider { .. } | Control::Step | Control::Button | Control::Field { .. } => 1.0,
        Control::Segmented { .. } => 0.75,
        Control::Readout | Control::Dial { .. } => 0.5,
    }
}

/// The label's width on the first line of a control row: whole, within the share the control
/// gives it ([`label_share`]).
fn label_w(width: f32, caps: f32, label: &str, control: &Control) -> f32 {
    laid_w(label, caps).min((width * label_share(control)).max(0.0))
}

/// The value's width beside the label on the first line: what it needs, and no more than
/// what is left of the label (the two never meet).
fn value_w(width: f32, caps: f32, label: &str, detail: &str, control: &Control) -> f32 {
    let room = (width - label_w(width, caps, label, control) - GAP * caps).max(0.0);
    laid_w(detail, caps).min(room)
}

/// The lines the segments of a segmented control take in a row `width` wide inside the row's
/// ends, from its second line on: as many as its words need, side by side in their order, a
/// segment never wider than the row; none for none.
pub fn segment_lines(width: f32, caps: f32, segments: &[String]) -> usize {
    // More than a line's worth at the start, so that the first word opens the first line.
    let mut lines = 0;
    let mut used = width + 1.0;
    for word in segments {
        let w = segment_w(width, caps, word);
        if used + w > width + 0.01 {
            lines += 1;
            used = 0.0;
        }
        used += w;
    }
    lines
}

/// A segment's width: its word as laid out and its padding, and never wider than the row
/// (`width`, inside its ends).
fn segment_w(width: f32, caps: f32, word: &str) -> f32 {
    (laid_w(word, caps) + SEGMENT_PAD * 2.0 * caps).min(width.max(0.0))
}

/// How many lines a control's row is, `width` being what it has inside the panel's padding:
/// one for a readout; one for a slider, a button or a field that fits beside the label, and
/// two for one that does not (it takes a line of its own under the label); one line and as
/// many as its segments need for a segmented control; [`DIAL_LINES`] for a dial. Whoever lays
/// the panel out gives the row this many times [`CONTROL_LINE`] capitals ([`lines_in`] reads
/// it back); the painter and a hit-test take a row's lines from its rectangle, so a value
/// that widens as a slider is dragged never re-lays the row.
pub fn control_lines(width: f32, caps: f32, label: &str, detail: &str, control: &Control) -> usize {
    let gap = GAP * caps;
    let room = width - label_w(width, caps, label, control) - gap;
    match control {
        Control::Readout => 1,
        Control::Slider { .. } => {
            if room - laid_w(detail, caps) - gap >= MIN_BESIDE * caps {
                1
            } else {
                2
            }
        }
        Control::Segmented { segments, .. } => {
            1 + segment_lines((width - ROW_END * caps * 2.0).max(0.0), caps, segments)
        }
        Control::Step => {
            if room - laid_w(detail, caps) - STEP_SIDE * 2.0 * caps - gap * 2.0 >= 0.0 {
                1
            } else {
                2
            }
        }
        Control::Button => {
            if room - laid_w(detail, caps) - BOX_PAD * 2.0 * caps - gap >= 0.0 {
                1
            } else {
                2
            }
        }
        Control::Field { .. } => {
            if room >= MIN_BESIDE * caps {
                1
            } else {
                2
            }
        }
        Control::Dial { .. } => DIAL_LINES,
    }
}

/// One line of a control row: the `line`th of the `lines` it has, counted from one, as a
/// rectangle across the row.
fn line_of(area: &Area, line: usize, lines: usize) -> Area {
    let h = area.h / lines.max(1) as f32;
    Area {
        x: area.x,
        y: area.y + h * line.saturating_sub(1) as f32,
        w: area.w,
        h,
    }
}

/// How many lines of [`CONTROL_LINE`] capitals a control's rectangle holds, as whoever laid
/// the panel out sized it ([`control_lines`]); one for a rectangle that is not one.
pub fn lines_in(area: &Area, caps: f32) -> usize {
    let unit = CONTROL_LINE * caps;
    if !(area.h.is_finite() && unit.is_finite() && unit > 0.0) {
        return 1;
    }
    ((area.h / unit).round() as usize).max(1)
}

/// A slider's track in its row: the whole line it lies on, so a press anywhere along it is
/// the slider's ([`share_at`] reads the pointer's place on it). Beside the label and the
/// value when the row is one line, across the last line otherwise.
pub fn track(area: &Area, caps: f32, label: &str, detail: &str) -> Area {
    let lines = lines_in(area, caps);
    let line = line_of(area, lines, lines);
    let left = area.x + ROW_END * caps;
    let right = area.x + area.w - ROW_END * caps;
    let (x, w) = if lines == 1 {
        let x =
            left + label_w(
                area.w,
                caps,
                label,
                &Control::Slider {
                    share: 0.0,
                    drag: false,
                },
            ) + GAP * caps;
        (
            x,
            right
                - x
                - GAP * caps
                - value_w(
                    area.w,
                    caps,
                    label,
                    detail,
                    &Control::Slider {
                        share: 0.0,
                        drag: false,
                    },
                ),
        )
    } else {
        (left, right - left)
    };
    Area {
        x,
        y: line.y,
        w: w.max(0.0),
        h: line.h,
    }
}

/// Where `x` lies along a track, 0 at its left and 1 at its right, and no further.
pub fn share_at(track: &Area, x: f32) -> f32 {
    if !(track.w.is_finite() && track.w > 0.0 && x.is_finite()) {
        return 0.0;
    }
    ((x - track.x) / track.w).clamp(0.0, 1.0)
}

/// The segments of a segmented control in its row: side by side from the row's left on its
/// second line, each as wide as its word and its padding, wrapped to the next line when the
/// next word does not fit ([`segment_lines`]). Empty for none.
pub fn segments(area: &Area, caps: f32, segments: &[String]) -> Vec<Area> {
    let lines = lines_in(area, caps);
    let left = area.x + ROW_END * caps;
    let width = (area.x + area.w - ROW_END * caps - left).max(0.0);
    let mut line = 2;
    let mut used = 0.0;
    segments
        .iter()
        .map(|word| {
            let w = segment_w(width, caps, word);
            if used > 0.0 && used + w > width + 0.01 {
                line += 1;
                used = 0.0;
            }
            let on = line_of(area, line.min(lines), lines);
            let area = Area {
                x: left + used,
                y: on.y,
                w,
                h: on.h,
            };
            used += w;
            area
        })
        .collect()
}

/// A step's two boxes in its row, `−` and `+`, squares of [`STEP_SIDE`] capitals: where a
/// slider's track would be when the row is one line (the `−` at its left end, the `+` at
/// its right), and at the right of the last line otherwise.
pub fn step_boxes(area: &Area, caps: f32, label: &str, detail: &str) -> (Area, Area) {
    let lines = lines_in(area, caps);
    let line = line_of(area, lines, lines);
    let side = line.h.min(caps * STEP_SIDE);
    let y = line.y + (line.h - side) * 0.5;
    let (x_less, x_more) = if lines == 1 {
        let t = track(area, caps, label, detail);
        (t.x, t.x + t.w - side)
    } else {
        let right = area.x + area.w - ROW_END * caps;
        (right - side * 2.0 - GAP * caps * 0.5, right - side)
    };
    (
        Area {
            x: x_less,
            y,
            w: side,
            h: side,
        },
        Area {
            x: x_more,
            y,
            w: side,
            h: side,
        },
    )
}

/// A button's box in its row: at the right of its last line, wide as its word and its
/// padding (on the second line when the label leaves no room, which is the row's lines).
pub fn button_box(area: &Area, caps: f32, word: &str) -> Area {
    let lines = lines_in(area, caps);
    let line = line_of(area, lines, lines);
    let w = laid_w(word, caps) + BOX_PAD * 2.0 * caps;
    let h = line.h.min(caps * 1.8);
    Area {
        x: area.x + area.w - ROW_END * caps - w,
        y: line.y + (line.h - h) * 0.5,
        w,
        h,
    }
}

/// A field's box in its row: from its label to the row's end on the first line, or across
/// the last line when the label leaves no room beside it.
pub fn field_box(area: &Area, caps: f32, label: &str) -> Area {
    let lines = lines_in(area, caps);
    let line = line_of(area, lines, lines);
    let left = area.x + ROW_END * caps;
    let right = area.x + area.w - ROW_END * caps;
    let x = if lines == 1 {
        left + label_w(area.w, caps, label, &Control::Field { caret: None }) + GAP * caps
    } else {
        left
    };
    let h = line.h.min(caps * 1.8);
    Area {
        x,
        y: line.y + (line.h - h) * 0.5,
        w: (right - x).max(0.0),
        h,
    }
}

/// The parts of a dial's row: the slider's track, across the second line of the room the
/// dial leaves, and the dial itself, a square at the right of the row.
pub fn dial_parts(area: &Area, caps: f32) -> (Area, Area) {
    let left = area.x + ROW_END * caps;
    let right = area.x + area.w - ROW_END * caps;
    let side = if area.h.is_finite() && area.w.is_finite() {
        area.h.max(0.0).min(area.w.max(0.0) * 0.5)
    } else {
        0.0
    };
    let dial = Area {
        x: right - side,
        y: area.y + (area.h - side) * 0.5,
        w: side,
        h: side,
    };
    let line = line_of(area, 2, DIAL_LINES);
    let track = Area {
        x: left,
        y: line.y,
        w: (dial.x - GAP * caps - left).max(0.0),
        h: line.h,
    };
    (track, dial)
}

/// The bearing of a point of a dial from its centre, degrees clockwise from north (north is
/// up the picture, east its right); `None` at the centre itself, or for a dial that is not
/// one.
pub fn bearing_at(dial: &Area, at: [f32; 2]) -> Option<f32> {
    let c = dial.centre();
    let (dx, dy) = (at[0] - c[0], at[1] - c[1]);
    let r = dial.w.min(dial.h) * 0.5;
    if !(dx.is_finite() && dy.is_finite() && r.is_finite() && r > 0.0) {
        return None;
    }
    if dx * dx + dy * dy < 1.0 {
        return None;
    }
    Some(dx.atan2(-dy).to_degrees().rem_euclid(360.0))
}

/// A slider's track and its knob: a bar in the dim colour, filled to the knob in the colour
/// of the words, the knob a circle that grows while it is dragged.
fn draw_track(
    painter: &egui::Painter,
    line: &Area,
    caps: f32,
    share: f32,
    drag: bool,
    text: egui::Color32,
    dim: egui::Color32,
) {
    if !(line.w.is_finite() && line.w > 0.0) {
        return;
    }
    let grown = if drag { DRAGGED } else { 1.0 };
    let t = TRACK * caps * grown;
    let y = line.centre()[1];
    let x0 = line.x;
    painter.rect_filled(
        egui::Rect::from_min_size(egui::Pos2::new(x0, y - t * 0.5), egui::Vec2::new(line.w, t)),
        t * 0.5,
        dim.linear_multiply(0.45),
    );
    let knob = x0
        + line.w
            * if share.is_finite() {
                share.clamp(0.0, 1.0)
            } else {
                0.0
            };
    if knob > x0 {
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::Pos2::new(x0, y - t * 0.5),
                egui::Vec2::new(knob - x0, t),
            ),
            t * 0.5,
            text,
        );
    }
    painter.circle(
        egui::Pos2::new(knob, y),
        KNOB * caps * 0.5 * grown,
        text,
        egui::Stroke::new(1.0, dim),
    );
}

/// A word centred in `area`, cut with an ellipsis where it is wider than the `room` it has.
fn word_centred(
    painter: &egui::Painter,
    word: &str,
    area: &Area,
    caps: f32,
    room: f32,
    ink: egui::Color32,
) {
    // Whole where it fits; else cut (a cut always ends in an ellipsis, so it is not asked for
    // first).
    let room = room.max(0.0);
    let whole = crate::inventory::galley_capped(painter, word, caps, ink, usize::MAX);
    let g = if whole.size().x > room {
        crate::inventory::cut_capped(painter, word, caps, ink, room, usize::MAX)
    } else {
        whole
    };
    let size = g.size();
    let c = area.centre();
    painter.galley(
        egui::Pos2::new(c[0] - size.x * 0.5, c[1] - size.y * 0.5),
        g,
        ink,
    );
}

/// A control row: its label, its control and its value, by what it is; the focus ring round
/// the row the keys act on (`at` is the pointer, for the segment or the button it rests on).
#[allow(clippy::too_many_arguments)]
fn draw_control(
    painter: &egui::Painter,
    row: &PanelRow,
    caps: f32,
    at: Option<[f32; 2]>,
    focused: bool,
    control: &Control,
    theme: &Theme,
    text: egui::Color32,
    dim: egui::Color32,
) {
    let area = row.area;
    if !(area.w.is_finite() && area.h.is_finite() && area.w > 0.0 && area.h > 0.0) {
        return;
    }
    let lines = lines_in(&area, caps) as f32;
    let line_h = area.h / lines;
    let round = caps * 0.25;
    let role = |which: Role, alpha: f64| color32(theme.palette.colors().role(which, alpha), 1.0);
    let hovered = at.is_some_and(|p| area.contains(p));
    // The focus ring: white, round the whole row, a shape and not a colour alone; a row the
    // pointer rests on takes a breath of the words' colour.
    if focused {
        painter.rect_stroke(
            area.rect().shrink(RING * 0.5),
            round,
            egui::Stroke::new(RING, color32(FOCUS, 1.0)),
            egui::StrokeKind::Inside,
        );
    } else if hovered && control.takes_click() {
        painter.rect_filled(area.rect(), round, text.linear_multiply(0.08));
    }
    let left = area.x + ROW_END * caps;
    let right = area.x + area.w - ROW_END * caps;
    let mid1 = area.y + line_h * 0.5;
    // The label: whole where it has the room, within the share its control gives it. The
    // value: what it needs, within what is left of the label.
    let label = |ink: egui::Color32| {
        text_at(
            painter,
            &row.text,
            (left, mid1),
            caps,
            ink,
            label_w(area.w, caps, &row.text, control),
        )
    };
    let value = |ink: egui::Color32| {
        text_right_cut(
            painter,
            &row.detail,
            (right, mid1),
            caps,
            ink,
            value_w(area.w, caps, &row.text, &row.detail, control),
        )
    };
    match control {
        Control::Readout => {
            label(dim);
            value(text);
        }
        Control::Slider { share, drag } => {
            label(text);
            value(if *drag { text } else { dim });
            draw_track(
                painter,
                &track(&area, caps, &row.text, &row.detail),
                caps,
                *share,
                *drag,
                text,
                dim,
            );
        }
        Control::Segmented {
            segments: words,
            lit,
        } => {
            label(text);
            if !row.detail.is_empty() {
                text_right_cut(
                    painter,
                    &row.detail,
                    (right, mid1),
                    caps,
                    dim,
                    value_w(area.w, caps, &row.text, &row.detail, control),
                );
            }
            let areas = segments(&area, caps, words);
            // A frame round the segments of each line they take.
            let mut run = 0;
            while run < areas.len() {
                let y = areas.get(run).map(|a| a.y).unwrap_or_default();
                let end = run
                    + areas
                        .iter()
                        .skip(run)
                        .take_while(|a| (a.y - y).abs() < 0.01)
                        .count();
                if let (Some(first), Some(last)) =
                    (areas.get(run), areas.get(end.saturating_sub(1)))
                {
                    painter.rect_stroke(
                        egui::Rect::from_min_max(
                            egui::Pos2::new(first.x, first.y + caps * 0.15),
                            egui::Pos2::new(last.x + last.w, last.y + last.h - caps * 0.15),
                        ),
                        round,
                        egui::Stroke::new(FRAME, dim),
                        egui::StrokeKind::Inside,
                    );
                }
                run = end.max(run + 1);
            }
            for (i, a) in areas.iter().enumerate() {
                let word = words.get(i).map(String::as_str).unwrap_or_default();
                let on = *lit == Some(i);
                let over = at.is_some_and(|p| a.contains(p));
                if on {
                    painter.rect_filled(a.rect(), round, role(Role::Objective, 0.30));
                } else if over {
                    painter.rect_filled(a.rect(), round, text.linear_multiply(0.10));
                }
                if i > 0 {
                    painter.line_segment(
                        [
                            egui::Pos2::new(a.x, a.y + caps * 0.35),
                            egui::Pos2::new(a.x, a.y + a.h - caps * 0.35),
                        ],
                        egui::Stroke::new(FRAME, dim),
                    );
                }
                word_centred(
                    painter,
                    word,
                    a,
                    caps,
                    a.w - SEGMENT_PAD * 1.2 * caps,
                    if on { role(Role::Objective, 1.0) } else { text },
                );
            }
        }
        Control::Step => {
            label(text);
            value(dim);
            let (less, more) = step_boxes(&area, caps, &row.text, &row.detail);
            for (b, sign) in [(&less, "\u{2212}"), (&more, "+")] {
                let over = at.is_some_and(|p| b.contains(p));
                if over {
                    painter.rect_filled(b.rect(), round, text.linear_multiply(0.12));
                }
                painter.rect_stroke(
                    b.rect(),
                    round,
                    egui::Stroke::new(RING, text),
                    egui::StrokeKind::Inside,
                );
                word_centred(painter, sign, b, caps, b.w, text);
            }
        }
        Control::Button => {
            label(text);
            let b = button_box(&area, caps, &row.detail);
            if hovered {
                painter.rect_filled(b.rect(), round, text.linear_multiply(0.12));
            }
            painter.rect_stroke(
                b.rect(),
                round,
                egui::Stroke::new(RING, text),
                egui::StrokeKind::Inside,
            );
            word_centred(painter, &row.detail, &b, caps, b.w - BOX_PAD * caps, text);
        }
        Control::Field { caret } => {
            label(if caret.is_some() { text } else { dim });
            let f = field_box(&area, caps, &row.text);
            let editing = caret.is_some();
            painter.rect_filled(f.rect(), round, color32([0.0, 0.0, 0.0, 0.35], 1.0));
            painter.rect_stroke(
                f.rect(),
                round,
                egui::Stroke::new(
                    if editing { RING } else { FRAME },
                    if editing { text } else { dim },
                ),
                egui::StrokeKind::Inside,
            );
            // The text from its start while it fits; else from as far along as makes its end
            // fit, so a caret at the end stays in view. One pass over the characters.
            let pad = BOX_PAD * caps * 0.6;
            let room = (f.w - pad * 2.0).max(0.0);
            let chars: Vec<char> = row.detail.chars().collect();
            let widths: Vec<f32> = chars.iter().map(|c| text_w(&c.to_string(), caps)).collect();
            let mut first = 0;
            let mut rest: f32 = widths.iter().sum();
            while first < chars.len() && rest > room {
                rest -= widths.get(first).copied().unwrap_or(0.0);
                first += 1;
            }
            let shown: String = chars.iter().skip(first).collect();
            let mid = f.centre()[1];
            let g = crate::inventory::galley_capped(painter, &shown, caps, text, usize::MAX);
            painter.galley(egui::Pos2::new(f.x + pad, mid - g.size().y * 0.5), g, text);
            if let Some(caret) = caret {
                let at = (*caret).min(chars.len()).saturating_sub(first);
                let before: String = chars.iter().skip(first).take(at).collect();
                let before =
                    crate::inventory::galley_capped(painter, &before, caps, text, usize::MAX);
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        egui::Pos2::new(f.x + pad + before.size().x, mid - caps * 0.8),
                        egui::Vec2::new(CARET, caps * 1.6),
                    ),
                    0.0,
                    text,
                );
            }
        }
        Control::Dial {
            deg,
            drag,
            share,
            sliding,
        } => {
            let (t, d) = dial_parts(&area, caps);
            label(text);
            text_right_cut(
                painter,
                &row.detail,
                (d.x - GAP * caps, mid1),
                caps,
                if *sliding { text } else { dim },
                (d.x - GAP * caps - left).max(0.0) * 0.6,
            );
            draw_track(painter, &t, caps, *share, *sliding, text, dim);
            let c = d.centre();
            let r = d.w.min(d.h) * 0.5 - RING;
            if !(r.is_finite() && r > 0.0) {
                return;
            }
            painter.circle_stroke(
                egui::Pos2::new(c[0], c[1]),
                r,
                egui::Stroke::new(FRAME, dim),
            );
            // The four quarters: north up the picture, east to its right.
            for k in 0..4 {
                let (sin, cos) = (core::f32::consts::FRAC_PI_2 * k as f32).sin_cos();
                let (dx, dy) = (sin, -cos);
                painter.line_segment(
                    [
                        egui::Pos2::new(c[0] + dx * (r - caps * 0.5), c[1] + dy * (r - caps * 0.5)),
                        egui::Pos2::new(c[0] + dx * r, c[1] + dy * r),
                    ],
                    egui::Stroke::new(FRAME, dim),
                );
            }
            // The arrow: from the centre to the rim, the way the wind comes from, with a head.
            let deg = if deg.is_finite() { *deg } else { 0.0 };
            let (sin, cos) = deg.to_radians().sin_cos();
            let (dx, dy) = (sin, -cos);
            painter.line_segment(
                [
                    egui::Pos2::new(c[0], c[1]),
                    egui::Pos2::new(c[0] + dx * (r - caps * 0.6), c[1] + dy * (r - caps * 0.6)),
                ],
                egui::Stroke::new(if *drag { RING } else { FRAME + 0.5 }, text),
            );
            let (bx, by) = (c[0] + dx * (r - caps * 0.9), c[1] + dy * (r - caps * 0.9));
            painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::Pos2::new(c[0] + dx * r, c[1] + dy * r),
                    egui::Pos2::new(bx - dy * caps * 0.45, by + dx * caps * 0.45),
                    egui::Pos2::new(bx + dy * caps * 0.45, by - dx * caps * 0.45),
                ],
                text,
                egui::Stroke::NONE,
            ));
            // The degrees under the centre.
            let said = format!("{deg:.0}°");
            let g = crate::inventory::galley_capped(painter, &said, caps * 0.85, text, usize::MAX);
            painter.galley(
                egui::Pos2::new(c[0] - g.size().x * 0.5, c[1] + caps * 0.2),
                g,
                text,
            );
        }
    }
}

/// How wide `text` is estimated to be with capitals `caps` pixels tall: its characters as
/// [`CHAR_CAPS`] capitals each, wide letters (capitals, digits and `M`, `W`) as a little more.
/// The layout and the painter agree on it, so what is drawn stays inside what was laid out.
pub fn text_w(text: &str, caps: f32) -> f32 {
    text.chars()
        .map(|c| {
            caps * if c.is_uppercase() || c.is_ascii_digit() || matches!(c, 'M' | 'W' | 'm' | 'w') {
                0.95
            } else if c == ' '
                || matches!(
                    c,
                    'i' | 'l'
                        | 'j'
                        | 't'
                        | 'f'
                        | 'r'
                        | 'I'
                        | '.'
                        | ','
                        | ':'
                        | ';'
                        | '|'
                        | '\''
                        | '!'
                )
            {
                0.42
            } else {
                CHAR_CAPS
            }
        })
        .sum()
}

/// How wide a chip's key frame is for `key`: its text and [`KEY_PAD`] on each side, at least
/// a square of the frame's height.
pub fn key_w(key: &str, caps: f32) -> f32 {
    (text_w(key, caps) + KEY_PAD * 2.0 * caps).max(KEY_FRAME * caps)
}

/// Draws a chip's words: its key in its frame, its text and its detail, in `ink` for the
/// text and the key, `dim` for the detail ([`PanelRowKind::Chip`], [`PanelRowKind::Chosen`]).
#[allow(clippy::too_many_arguments)]
fn draw_chip(
    painter: &egui::Painter,
    row: &PanelRow,
    key: &str,
    ink: egui::Color32,
    text: egui::Color32,
    dim: egui::Color32,
    caps: f32,
    pad: f32,
    mid: f32,
) {
    let _ = text;
    let x = row.area.x;
    let mut left = x;
    if !key.is_empty() {
        let w = key_w(key, caps);
        let key_box = egui::Rect::from_min_size(
            egui::Pos2::new(x, mid - caps * KEY_FRAME * 0.5),
            egui::Vec2::new(w, caps * KEY_FRAME),
        );
        painter.rect_stroke(
            key_box,
            0.0,
            egui::Stroke::new(KEY_STROKE, ink),
            egui::StrokeKind::Inside,
        );
        let g = crate::inventory::galley_capped(painter, key, caps, ink, usize::MAX);
        let size = g.size();
        painter.galley(
            egui::Pos2::new(key_box.center().x - size.x * 0.5, mid - size.y * 0.5),
            g,
            ink,
        );
        left = x + w + KEY_GAP * caps;
    }
    let right = row.area.x + row.area.w - pad * CHIP_RIGHT_INSET;
    let detail_w = text_right_cut(
        painter,
        &row.detail,
        (right, mid),
        caps * 0.8,
        dim,
        row.area.w * 0.6,
    );
    text_at(
        painter,
        &row.text,
        (left, mid),
        caps,
        ink,
        (right - left - detail_w - pad * CHIP_NOTE_GAP).max(0.0),
    );
}

/// How wide a chip is: its key frame, the gap and its verb, its note at the right (a
/// count, what it takes back) and the insets [`paint`] leaves round them. Whoever lays chips
/// out gives them at least this.
pub fn chip_w(key: &str, verb: &str, detail: &str, caps: f32) -> f32 {
    let pad = caps * ROW_PAD;
    let key_part = if key.is_empty() {
        0.0
    } else {
        key_w(key, caps) + KEY_GAP * caps
    };
    let note = if detail.is_empty() {
        0.0
    } else {
        pad * CHIP_NOTE_GAP + text_w(detail, caps * 0.8)
    };
    key_part + text_w(verb, caps) + note + pad * CHIP_RIGHT_INSET
}

/// Draws the panels on the picture. `image_of` gives the texture of a tile's picture by the
/// path the panel names ([`PanelFrame::images`]), or `None` when it was not handed over: the
/// tile then draws its glyph.
pub fn paint(
    painter: &egui::Painter,
    frame: &PanelFrame,
    theme: &Theme,
    image_of: &dyn Fn(&str) -> Option<egui::TextureId>,
) {
    let text = color32(theme.chrome(Chrome::Text, TEXT), 1.0);
    let dim = color32(theme.chrome(Chrome::Dim, DIM), 1.0);
    let role = |which: Role, alpha: f64| color32(theme.palette.colors().role(which, alpha), 1.0);
    for panel in &frame.panels {
        let caps = panel.caps;
        if !(caps.is_finite() && caps > 0.0) {
            continue;
        }
        let strip = panel.title.is_empty();
        let round = if strip { 0.0 } else { caps * 0.35 };
        let pad = caps * ROW_PAD;
        painter.rect_filled(
            panel.area.rect(),
            round,
            color32(theme.panel(), PANEL_ALPHA),
        );
        painter.rect_stroke(
            panel.area.rect(),
            round,
            egui::Stroke::new(1.0, dim.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
        if !strip {
            title_at(
                painter,
                &panel.title,
                (panel.area.x + pad, panel.area.y + caps * 1.6),
                caps * 1.25,
                text,
                panel.area.w - pad * 2.0,
            );
        }
        for row in &panel.rows {
            let mid = row.area.centre()[1];
            let hovered = frame.pointer.is_some_and(|at| row.area.contains(at));
            match &row.kind {
                PanelRowKind::Heading => {
                    draw_line(painter, row, dim, dim, caps * 0.8);
                }
                PanelRowKind::Line => {
                    draw_line(painter, row, dim, dim, caps);
                }
                PanelRowKind::Warning => {
                    draw_line(
                        painter,
                        row,
                        role(Role::Warning, 1.0),
                        role(Role::Warning, 0.8),
                        caps,
                    );
                }
                PanelRowKind::Field => {
                    painter.rect_stroke(
                        row.area.rect(),
                        round,
                        egui::Stroke::new(1.0, dim),
                        egui::StrokeKind::Inside,
                    );
                    draw_line(painter, row, text, dim, caps);
                }
                PanelRowKind::Choice { chosen } => {
                    if *chosen {
                        painter.rect_filled(row.area.rect(), round, role(Role::Objective, 0.30));
                    } else if hovered {
                        painter.rect_filled(row.area.rect(), round, role(Role::Objective, 0.16));
                    }
                    let ink = if *chosen {
                        role(Role::Objective, 1.0)
                    } else {
                        text
                    };
                    draw_line(painter, row, ink, dim, caps);
                }
                PanelRowKind::Chosen { key, .. } => {
                    painter.rect_filled(row.area.rect(), round, role(Role::Objective, 0.30));
                    let ink = role(Role::Objective, 1.0);
                    draw_chip(painter, row, key, ink, text, dim, caps, pad, mid);
                }
                PanelRowKind::Chip { key, dim: out, .. } => {
                    if hovered && !*out && row.takes_click() {
                        painter.rect_filled(row.area.rect(), round, role(Role::Objective, 0.16));
                    }
                    let ink = if *out { dim } else { text };
                    draw_chip(painter, row, key, ink, text, dim, caps, pad, mid);
                }
                PanelRowKind::Tile {
                    image,
                    glyph,
                    chosen,
                } => {
                    if *chosen {
                        painter.rect_filled(row.area.rect(), round, role(Role::Objective, 0.30));
                        painter.rect_stroke(
                            row.area.rect(),
                            round,
                            egui::Stroke::new(1.5, role(Role::Objective, 1.0)),
                            egui::StrokeKind::Inside,
                        );
                    } else if hovered {
                        painter.rect_filled(row.area.rect(), round, role(Role::Objective, 0.16));
                    }
                    // The picture: a square at the top of the tile, as wide as it is, over
                    // its name.
                    let side = row.area.w.min(row.area.h - caps * TILE_NAME);
                    let square = egui::Rect::from_min_size(
                        egui::Pos2::new(row.area.x + (row.area.w - side) * 0.5, row.area.y),
                        egui::Vec2::splat(side),
                    );
                    let inset = square.shrink(caps * TILE_INSET);
                    match image_of(image).filter(|_| !image.is_empty()) {
                        Some(texture) => {
                            painter.image(
                                texture,
                                inset,
                                egui::Rect::from_min_max(
                                    egui::Pos2::ZERO,
                                    egui::Pos2::new(1.0, 1.0),
                                ),
                                egui::Color32::WHITE,
                            );
                        }
                        None => {
                            glyph.paint(painter, inset, role(Role::Objective, 1.0), caps);
                        }
                    }
                    // Its name under it, centred and cut with an ellipsis, inside the
                    // picture's inset: it never runs to the tile's edge.
                    let room = (row.area.w - caps * TILE_INSET * 2.0).max(0.0);
                    let name_w = text_w(&row.text, caps * 0.9).min(room);
                    text_at(
                        painter,
                        &row.text,
                        (
                            row.area.x + caps * TILE_INSET + (room - name_w) * 0.5,
                            row.area.y + side + caps * TILE_NAME * 0.5,
                        ),
                        caps * 0.9,
                        if *chosen {
                            role(Role::Objective, 1.0)
                        } else {
                            text
                        },
                        room,
                    );
                    // How many stand in the world, in the picture's corner.
                    text_right_cut(
                        painter,
                        &row.detail,
                        (inset.right() - caps * 0.1, inset.top() + caps * 0.6),
                        caps * 0.75,
                        dim,
                        inset.width() * 0.6,
                    );
                }
                PanelRowKind::Control { focused, control } => {
                    draw_control(
                        painter,
                        row,
                        caps,
                        frame.pointer,
                        *focused,
                        control,
                        theme,
                        text,
                        dim,
                    );
                }
                PanelRowKind::Journal {
                    head,
                    warning,
                    alpha,
                } => {
                    let alpha = alpha.clamp(0.0, 1.0);
                    if alpha <= 0.0 {
                        continue;
                    }
                    let ink = if *warning {
                        role(Role::Warning, 1.0)
                    } else {
                        text
                    };
                    let head_ink = if *warning { ink } else { dim };
                    let left = row.area.x;
                    let right = row.area.x + row.area.w;
                    let head_w = text_at(
                        painter,
                        head,
                        (left, mid),
                        caps,
                        head_ink.gamma_multiply(alpha),
                        row.area.w,
                    );
                    text_at(
                        painter,
                        &row.text,
                        (left + head_w, mid),
                        caps,
                        ink.gamma_multiply(alpha),
                        (right - left - head_w).max(0.0),
                    );
                }
            }
        }
    }
}

impl TileGlyph {
    /// The line drawing, in `square`, with `ink` and a stroke of [`GLYPH_STROKE`] capitals.
    fn paint(self, painter: &egui::Painter, square: egui::Rect, ink: egui::Color32, caps: f32) {
        let at = |u: f32, v: f32| {
            egui::Pos2::new(
                square.left() + u.clamp(0.0, 1.0) * square.width(),
                square.top() + v.clamp(0.0, 1.0) * square.height(),
            )
        };
        let stroke = egui::Stroke::new((caps * GLYPH_STROKE).max(1.0), ink);
        let circle = |centre: egui::Pos2, radius: f32| {
            painter.circle_stroke(centre, radius * square.width().min(square.height()), stroke);
        };
        let polyline = |points: &[[f32; 2]]| {
            let points: Vec<egui::Pos2> = points.iter().map(|&[u, v]| at(u, v)).collect();
            if points.len() > 1 {
                painter.add(egui::Shape::line(points, stroke));
            }
        };
        match self {
            TileGlyph::Vehicle => {
                polyline(&[
                    [0.10, 0.62],
                    [0.10, 0.48],
                    [0.28, 0.48],
                    [0.40, 0.30],
                    [0.66, 0.30],
                    [0.78, 0.48],
                    [0.90, 0.48],
                    [0.90, 0.62],
                    [0.10, 0.62],
                ]);
                circle(at(0.30, 0.64), 0.11);
                circle(at(0.70, 0.64), 0.11);
            }
            TileGlyph::Figure => {
                circle(at(0.5, 0.24), 0.12);
                polyline(&[[0.5, 0.36], [0.5, 0.66]]);
                polyline(&[[0.26, 0.47], [0.5, 0.43], [0.74, 0.47]]);
                polyline(&[[0.5, 0.66], [0.32, 0.90]]);
                polyline(&[[0.5, 0.66], [0.68, 0.90]]);
            }
            TileGlyph::Crate => {
                polyline(&[
                    [0.14, 0.26],
                    [0.86, 0.26],
                    [0.86, 0.84],
                    [0.14, 0.84],
                    [0.14, 0.26],
                ]);
                polyline(&[[0.14, 0.26], [0.86, 0.84]]);
                polyline(&[[0.86, 0.26], [0.14, 0.84]]);
            }
            TileGlyph::Cube => {
                polyline(&[
                    [0.12, 0.38],
                    [0.60, 0.38],
                    [0.60, 0.88],
                    [0.12, 0.88],
                    [0.12, 0.38],
                ]);
                polyline(&[[0.40, 0.12], [0.88, 0.12], [0.88, 0.62], [0.60, 0.88]]);
                polyline(&[[0.12, 0.38], [0.40, 0.12]]);
                polyline(&[[0.60, 0.38], [0.88, 0.12]]);
            }
            TileGlyph::Lamp => {
                circle(at(0.5, 0.30), 0.14);
                polyline(&[[0.5, 0.08], [0.5, 0.02]]);
                polyline(&[[0.72, 0.30], [0.80, 0.30]]);
                polyline(&[[0.28, 0.30], [0.20, 0.30]]);
                polyline(&[[0.65, 0.15], [0.71, 0.09]]);
                polyline(&[[0.35, 0.15], [0.29, 0.09]]);
                polyline(&[[0.5, 0.44], [0.5, 0.66]]);
                polyline(&[
                    [0.36, 0.66],
                    [0.64, 0.66],
                    [0.74, 0.86],
                    [0.26, 0.86],
                    [0.36, 0.66],
                ]);
            }
            TileGlyph::Flag => {
                polyline(&[[0.32, 0.12], [0.32, 0.88]]);
                polyline(&[[0.32, 0.14], [0.80, 0.30], [0.32, 0.46]]);
                polyline(&[[0.16, 0.88], [0.48, 0.88]]);
            }
            TileGlyph::Dot => {
                circle(at(0.5, 0.5), 0.34);
                painter.circle_filled(
                    at(0.5, 0.5),
                    0.08 * square.width().min(square.height()),
                    ink,
                );
            }
        }
    }
}

/// A row's words: its detail at the right, its text from the left over the rest.
fn draw_line(
    painter: &egui::Painter,
    row: &PanelRow,
    ink: egui::Color32,
    dim: egui::Color32,
    size: f32,
) {
    let caps = size;
    let mid = row.area.centre()[1];
    let pad = caps * 0.7;
    let left = row.area.x + pad * 0.6;
    let right = row.area.x + row.area.w - pad * 0.6;
    let detail_w = text_right_cut(
        painter,
        &row.detail,
        (right, mid),
        caps * 0.8,
        dim,
        row.area.w * 0.4,
    );
    text_at(
        painter,
        &row.text,
        (left, mid),
        size,
        ink,
        (right - left - detail_w - pad * 0.5).max(0.0),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_estimates_grow_with_the_text_and_a_chip_is_its_key_and_its_verb() {
        assert_eq!(text_w("", 10.0), 0.0);
        assert!(text_w("move", 10.0) < text_w("patrol", 10.0));
        assert!(text_w("MMMM", 10.0) > text_w("iiii", 10.0));
        // A key frame is at least a square of the frame's height; a chip adds the gap and
        // the verb; without a key there is no frame and no gap.
        assert_eq!(key_w("H", 10.0), 19.0);
        assert!(key_w("Ctrl+D", 10.0) > 19.0);
        // A chip is its key, the gap, its verb, the insets of its note and of its right edge.
        assert_eq!(
            chip_w("", "keys", "", 10.0),
            text_w("keys", 10.0) + 7.0 * CHIP_RIGHT_INSET
        );
        assert_eq!(
            chip_w("H", "hold", "", 10.0),
            key_w("H", 10.0) + KEY_GAP * 10.0 + text_w("hold", 10.0) + 7.0 * CHIP_RIGHT_INSET
        );
        assert!(
            chip_w("Z", "take back", "· 2 removed", 10.0)
                > chip_w("Z", "take back", "", 10.0) + text_w("· 2 removed", 8.0)
        );
    }

    #[test]
    fn a_hit_is_a_choice_or_a_chip_and_the_text_rows_take_none() {
        let row = |id: &str, kind: PanelRowKind| PanelRow {
            id: id.into(),
            area: Area {
                x: 10.0,
                y: 10.0,
                w: 50.0,
                h: 20.0,
            },
            text: String::new(),
            detail: String::new(),
            kind,
        };
        let frame = PanelFrame {
            panels: vec![Panel {
                area: Area {
                    x: 0.0,
                    y: 0.0,
                    w: 100.0,
                    h: 100.0,
                },
                title: String::new(),
                caps: 10.0,
                rows: vec![
                    row("line", PanelRowKind::Line),
                    row(
                        "chip",
                        PanelRowKind::Chip {
                            key: "H".into(),
                            dim: false,
                            click: true,
                        },
                    ),
                    row(
                        "journal",
                        PanelRowKind::Journal {
                            head: String::new(),
                            warning: false,
                            alpha: 1.0,
                        },
                    ),
                ],
            }],
            pointer: None,
        };
        assert!(frame.covers([20.0, 20.0]));
        assert_eq!(frame.hit([20.0, 20.0]).map(|r| r.id.as_str()), Some("chip"));
        // The journal line takes no click, and a plain line neither.
        assert!(!frame.row("journal").unwrap().takes_click());
        assert!(!frame.row("line").unwrap().takes_click());
    }

    fn slider(share: f32) -> Control {
        Control::Slider { share, drag: false }
    }

    fn dial() -> Control {
        Control::Dial {
            deg: 250.0,
            drag: false,
            share: 0.1,
            sliding: false,
        }
    }

    #[test]
    fn a_control_row_is_as_many_lines_as_its_control_needs() {
        // A row of the inspector at 960 x 540: the panel is 202 pixels wide inside its
        // padding and its capitals are 11.9 pixels.
        let (wide, narrow, caps) = (202.5, 80.0, 11.9);
        let segmented = Control::Segmented {
            segments: vec!["hold".into(), "guard".into()],
            lit: Some(0),
        };
        // A readout is one line; a slider is too when its label, its track and its value fit
        // on the line.
        assert_eq!(
            control_lines(wide, caps, "Health", "95 of 100", &Control::Readout),
            1
        );
        assert_eq!(control_lines(wide, caps, "Rain", "0 %", &slider(0.5)), 1);
        // A long value leaves the track too little beside it: the track takes the second line.
        assert_eq!(
            control_lines(wide, caps, "Health", "95 of 100", &slider(0.5)),
            2
        );
        // Under a long label, or in a narrow panel, the track takes the second line.
        assert_eq!(
            control_lines(
                wide,
                caps,
                "Alertness and the weather",
                "100 %",
                &slider(0.5)
            ),
            2
        );
        assert_eq!(
            control_lines(narrow, caps, "Health", "95 of 100", &slider(0.5)),
            2
        );
        // A segmented control is two lines: the label with its caption, then its segments; a
        // third when its words do not fit on one line; a dial three.
        assert_eq!(control_lines(wide, caps, "Order", "", &segmented), 2);
        let formations = Control::Segmented {
            segments: vec![
                "none".into(),
                "line".into(),
                "wedge".into(),
                "column".into(),
            ],
            lit: None,
        };
        assert_eq!(
            control_lines(wide, caps, "Formation", "mixed", &formations),
            3
        );
        assert_eq!(
            segment_lines(wide, caps, &["no side".into(), "blue".into()]),
            1
        );
        assert_eq!(control_lines(wide, caps, "Wind", "3 m/s", &dial()), 3);
        // A button beside its label, or under a long one; a field from its label to the row's
        // end, or under a label that leaves no room.
        assert_eq!(
            control_lines(wide, caps, "Timer `bell`", "start", &Control::Button),
            1
        );
        assert_eq!(
            control_lines(
                wide,
                caps,
                "Timer `the bell of the hour`",
                "stop",
                &Control::Button
            ),
            2
        );
        assert_eq!(
            control_lines(wide, caps, "Name", "Scout", &Control::Field { caret: None }),
            1
        );
        assert_eq!(
            control_lines(
                narrow,
                caps,
                "Group",
                "alpha",
                &Control::Field { caret: None }
            ),
            2
        );
        // A readout only says: no click, no ring; every other control takes both.
        assert!(!Control::Readout.takes_click());
        assert!(!Control::Readout.takes_focus());
        for control in [
            slider(0.5),
            segmented.clone(),
            Control::Button,
            Control::Field { caret: Some(2) },
            dial(),
        ] {
            assert!(
                control.takes_click() && control.takes_focus(),
                "{control:?}"
            );
        }
    }

    /// What [`paint`] drew of a panel's words, with the engine's fonts and no GPU: the texts
    /// of its galleys.
    fn painted(frame: &PanelFrame) -> Vec<String> {
        let ctx = crate::ui::engine_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960.0, 540.0),
            )),
            ..Default::default()
        };
        let theme = Theme::new(gamecraft_project::palette::Palette::Default, 1.0);
        let mut output = ctx.run_ui(input, |ui| {
            paint(&ui.painter().clone(), frame, &theme, &|_| None)
        });
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect()
    }

    /// How wide the engine's font draws `word` with capitals `caps` tall.
    fn drawn_w(word: &str, caps: f32) -> f32 {
        let ctx = crate::ui::engine_context();
        let mut width = 0.0;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            width = ui
                .painter()
                .layout_no_wrap(
                    word.into(),
                    crate::ui::font_id(crate::ui::Face::Body, caps),
                    egui::Color32::WHITE,
                )
                .size()
                .x;
        });
        output.textures_delta.clear();
        width
    }

    #[test]
    fn a_control_word_is_never_cut_where_it_was_laid_out_to_fit() {
        // The words of the inspector and of the world panel, in English and in nl-BE: what
        // the font draws is never wider than what a control gives them ([`laid_w`]).
        let words = [
            "Entity",
            "Name",
            "Health",
            "Side",
            "Order",
            "Alertness",
            "Stance",
            "Group",
            "Formation",
            "Time of day",
            "Rain",
            "Mist",
            "Clouds",
            "Wind",
            "Sight",
            "100 of 100",
            "14:00",
            "3 m/s",
            "hold",
            "guard",
            "safe",
            "aware",
            "combat",
            "stand",
            "crouch",
            "prone",
            "none",
            "line",
            "wedge",
            "column",
            "no side",
            "blue",
            "start",
            "stop",
            "mixed",
            "Entiteit",
            "Naam",
            "Gezondheid",
            "Kant",
            "Alertheid",
            "Houding",
            "Groep",
            "Formatie",
            "Tijd van de dag",
            "Regen",
            "Wolken",
            "Zicht",
            "starten",
            "stoppen",
            "gemengd",
            "houden",
            "bewaken",
            "veilig",
            "alert",
            "gevecht",
            "staan",
            "hurken",
            "liggen",
            "geen",
            "lijn",
            "wig",
            "kolom",
            "geen kant",
            "open",
            "done",
            "failed",
        ];
        for caps in [9.0, 11.88, 16.0] {
            for word in words {
                let drawn = drawn_w(word, caps);
                assert!(
                    drawn <= laid_w(word, caps),
                    "{word:?} at {caps}: drawn {drawn}, laid out {}",
                    laid_w(word, caps)
                );
            }
        }
        // The inspector of one character at 960 x 540, as the mode lays it out: no word of it
        // is cut, the labels whole, the segments' words whole.
        let caps = 11.88;
        let (x, y, w) = (19.836, 29.16, 202.344);
        let rows: Vec<(&str, &str, Control)> = vec![
            ("Entity", "Alpha 1 · entity 4", Control::Readout),
            ("Name", "Alpha 1", Control::Field { caret: None }),
            ("Health", "100 of 100", slider(1.0)),
            (
                "Side",
                "blue",
                Control::Segmented {
                    segments: vec!["no side".into(), "blue".into()],
                    lit: Some(1),
                },
            ),
            (
                "Order",
                "hold",
                Control::Segmented {
                    segments: vec!["hold".into(), "guard".into()],
                    lit: Some(0),
                },
            ),
            (
                "Alertness",
                "safe",
                Control::Segmented {
                    segments: vec!["safe".into(), "aware".into(), "combat".into()],
                    lit: Some(0),
                },
            ),
            (
                "Stance",
                "stand",
                Control::Segmented {
                    segments: vec!["stand".into(), "crouch".into(), "prone".into()],
                    lit: Some(0),
                },
            ),
            ("Group", "none", Control::Field { caret: None }),
            (
                "Formation",
                "none",
                Control::Segmented {
                    segments: vec![
                        "none".into(),
                        "line".into(),
                        "wedge".into(),
                        "column".into(),
                    ],
                    lit: None,
                },
            ),
        ];
        let mut at = y;
        let mut rows = rows
            .into_iter()
            .map(|(label, detail, control)| {
                let h =
                    CONTROL_LINE * caps * control_lines(w, caps, label, detail, &control) as f32;
                let row = PanelRow {
                    id: format!("row:{label}"),
                    area: Area { x, y: at, w, h },
                    text: label.into(),
                    detail: detail.into(),
                    kind: PanelRowKind::Control {
                        focused: false,
                        control,
                    },
                };
                at += h + caps * 0.08;
                row
            })
            .collect::<Vec<_>>();
        let frame = PanelFrame {
            panels: vec![Panel {
                area: Area {
                    x: 11.52,
                    y,
                    w: 218.976,
                    h: at - y + caps,
                },
                title: "Inspector".into(),
                caps,
                rows: std::mem::take(&mut rows),
            }],
            pointer: None,
        };
        let texts = painted(&frame);
        for word in [
            "Health",
            "Alertness",
            "Formation",
            "100 of 100",
            "no side",
            "blue",
            "hold",
            "guard",
            "safe",
            "aware",
            "combat",
            "stand",
            "crouch",
            "prone",
            "none",
            "line",
            "wedge",
            "column",
        ] {
            assert!(
                texts.iter().any(|t| t == word),
                "{word:?} is drawn whole; drawn: {texts:?}"
            );
        }
        assert!(
            !texts
                .iter()
                .any(|t| t.ends_with('\u{2026}') && !t.contains("·")),
            "nothing but the entity's long readout is cut: {texts:?}"
        );
    }

    #[test]
    fn the_parts_of_a_control_lie_in_its_row_and_follow_its_lines() {
        let caps = 11.9;
        let row = Area {
            x: 10.0,
            y: 100.0,
            w: 202.5,
            h: CONTROL_LINE * caps,
        };
        // A slider beside its label: the track lies right of the label and left of the value,
        // inside the row, and is as wide as it needs to be.
        let t = track(&row, caps, "Rain", "0 %");
        assert!(
            t.x > row.x + text_w("Rain", caps) && t.x + t.w < row.x + row.w - text_w("0 %", caps),
            "{t:?}"
        );
        assert!(t.y >= row.y && t.y + t.h <= row.y + row.h, "{t:?}");
        assert!(t.w >= MIN_BESIDE * caps - 0.01, "{t:?}");
        // The share follows the pointer along the track, and no further than its ends.
        assert_eq!(share_at(&t, t.x), 0.0);
        assert!((share_at(&t, t.x + t.w * 0.5) - 0.5).abs() < 1e-3);
        assert_eq!(share_at(&t, t.x + t.w), 1.0);
        assert_eq!(share_at(&t, t.x - 50.0), 0.0);
        assert_eq!(share_at(&t, t.x + t.w + 50.0), 1.0);
        // Under a long label the track is on the second line, across the row.
        let two = Area {
            h: CONTROL_LINE * caps * 2.0,
            ..row
        };
        let t2 = track(&two, caps, "Alertness and the weather of the hour", "100 %");
        assert!(t2.y >= row.y + CONTROL_LINE * caps && t2.w > t.w, "{t2:?}");
        // The segments lie side by side from the row's left, each as wide as its word and its
        // padding, on the lines after the label, wrapping when the next word does not fit;
        // the last inside the row.
        let words = ["none", "line", "wedge", "column"].map(String::from);
        let seg = Area {
            h: CONTROL_LINE * caps * 3.0,
            ..row
        };
        let areas = segments(&seg, caps, &words);
        assert_eq!(areas.len(), 4);
        assert!(
            (areas[0].x - (seg.x + ROW_END * caps)).abs() < 0.01
                && (areas[1].x - areas[0].x - areas[0].w).abs() < 0.01
                && (areas[2].x - areas[1].x - areas[1].w).abs() < 0.01,
            "side by side from the row's left: {:?}",
            &areas[..3]
        );
        assert!(
            (areas[0].y - (seg.y + CONTROL_LINE * caps)).abs() < 0.01
                && (areas[1].y - areas[0].y).abs() < 0.01
                && (areas[2].y - areas[0].y).abs() < 0.01,
            "three share the second line: {:?}",
            &areas[..3]
        );
        assert!(
            (areas[3].y - (seg.y + CONTROL_LINE * caps * 2.0)).abs() < 0.01
                && (areas[3].x - (seg.x + ROW_END * caps)).abs() < 0.01,
            "the last takes the third, from the row's left: {:?}",
            areas[3]
        );
        for last in [&areas[2], &areas[3]] {
            assert!(
                last.x + last.w <= seg.x + seg.w - ROW_END * caps + 0.01,
                "{last:?}"
            );
        }
        assert!(areas[0].w > areas[1].w, "a longer word is a wider segment");
        // Too narrow for a word: its segment is the row's width, none past the row's end.
        let short = Area {
            w: 40.0,
            h: CONTROL_LINE * caps * 3.0,
            ..seg
        };
        let two = ["hold", "guard"].map(String::from);
        let shared = segments(&short, caps, &two);
        assert!(
            shared[1].x + shared[1].w <= short.x + short.w - ROW_END * caps + 0.01,
            "{shared:?}"
        );
        assert!(
            (shared[0].w - shared[1].w).abs() < 0.01 && shared[1].y > shared[0].y,
            "{shared:?}"
        );
        // A button at the right of its line, a field from its label to the row's end.
        let b = button_box(&row, caps, "start");
        assert!(
            (b.x + b.w - (row.x + row.w - ROW_END * caps)).abs() < 0.01
                && b.y >= row.y
                && b.y + b.h <= row.y + row.h
                && b.w >= text_w("start", caps),
            "{b:?}"
        );
        let f = field_box(&row, caps, "Name");
        assert!(
            f.x > row.x + text_w("Name", caps) && f.x + f.w <= row.x + row.w && f.x < b.x,
            "{f:?}"
        );
        // A dial: a square at the right of its row, the slider's track beside it, under the
        // label's line.
        let tall = Area {
            h: CONTROL_LINE * caps * 3.0,
            ..row
        };
        let (t3, d) = dial_parts(&tall, caps);
        assert!(
            d.x + d.w <= row.x + row.w + 0.01
                && d.h >= CONTROL_LINE * caps * 2.0
                && (d.w - d.h).abs() < 0.01
                && d.y >= tall.y
                && d.y + d.h <= tall.y + tall.h,
            "{d:?}"
        );
        // (A third of the row's height is a hair under a line: a hundredth of a pixel.)
        assert!(
            t3.x + t3.w < d.x && t3.y >= tall.y + CONTROL_LINE * caps - 0.01,
            "{t3:?}"
        );
        // The bearing of a point of the dial: 0 is north (above the centre), 90 east; the
        // centre itself is none.
        let c = d.centre();
        assert_eq!(bearing_at(&d, [c[0], c[1] - 10.0]), Some(0.0));
        assert_eq!(bearing_at(&d, [c[0] + 10.0, c[1]]), Some(90.0));
        let north_west = bearing_at(&d, [c[0] - 3.0, c[1] - 3.0]).expect("a bearing");
        assert!((north_west - 315.0).abs() < 0.5, "{north_west}");
        let south_west = bearing_at(&d, [c[0] - 3.0, c[1] + 3.0]).expect("a bearing");
        assert!((south_west - 225.0).abs() < 0.5, "{south_west}");
        assert_eq!(bearing_at(&d, c), None);
        // A control row is hit like a choice, and a readout is not.
        let row = |id: &str, y: f32, control: Control| PanelRow {
            id: id.into(),
            area: Area {
                x: 10.0,
                y,
                w: 50.0,
                h: 20.0,
            },
            text: String::new(),
            detail: String::new(),
            kind: PanelRowKind::Control {
                focused: false,
                control,
            },
        };
        let frame = PanelFrame {
            panels: vec![Panel {
                area: Area {
                    x: 0.0,
                    y: 0.0,
                    w: 100.0,
                    h: 100.0,
                },
                title: String::new(),
                caps: 10.0,
                rows: vec![
                    row("readout", 10.0, Control::Readout),
                    row("button", 30.0, Control::Button),
                ],
            }],
            pointer: None,
        };
        assert_eq!(frame.hit([20.0, 15.0]), None);
        assert_eq!(
            frame.hit([20.0, 35.0]).map(|r| r.id.as_str()),
            Some("button")
        );
    }

    /// What [`paint`] paints of one row, without a GPU: each text's words, its left edge
    /// and its width.
    fn painted_row(row: PanelRow, caps: f32) -> Vec<(String, f32, f32)> {
        let ctx = egui::Context::default();
        let frame = PanelFrame {
            panels: vec![Panel {
                area: Area {
                    x: 90.0,
                    y: 90.0,
                    w: 80.0,
                    h: 80.0,
                },
                title: String::new(),
                caps,
                rows: vec![row],
            }],
            pointer: None,
        };
        let theme = Theme::new(gamecraft_project::palette::Palette::Default, 1.0);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 360.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            paint(&ui.painter().clone(), &frame, &theme, &|_| None);
        });
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_string(), t.pos.x, t.galley.size().x))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_tile_s_name_is_cut_with_an_ellipsis_inside_the_tile() {
        // A tile of 60 pixels with capitals of 9.7: a name too long for it is cut with an
        // ellipsis, and what stays lies inside the picture's inset, never at the tile's
        // edge; a short name is whole, and inside the inset too.
        let caps = 9.7;
        let inset = caps * TILE_INSET;
        let tile = |name: &str| PanelRow {
            id: "prefab:crate".into(),
            area: Area {
                x: 100.0,
                y: 100.0,
                w: 60.0,
                h: 60.0,
            },
            text: name.into(),
            detail: String::new(),
            kind: PanelRowKind::Tile {
                image: String::new(),
                glyph: TileGlyph::Crate,
                chosen: false,
            },
        };
        let name = |texts: &[(String, f32, f32)]| {
            texts
                .iter()
                .find(|(t, ..)| t.ends_with('…') || t == "Marker")
                .unwrap_or_else(|| panic!("the tile's name among {texts:?}"))
                .clone()
        };
        let inside = |text: &(String, f32, f32)| {
            text.1 >= 100.0 + inset - 0.01 && text.1 + text.2 <= 160.0 - inset + 0.01
        };
        let long = name(&painted_row(tile("A name far too long for the tile"), caps));
        assert!(long.0.ends_with('…'), "{long:?}");
        assert!(
            long.0.chars().count() >= 8,
            "most of the tile is used: {long:?}"
        );
        assert!(
            inside(&long),
            "the cut name leaves the tile's inset: {long:?}"
        );
        let short = name(&painted_row(tile("Marker"), caps));
        assert_eq!(short.0, "Marker");
        assert!(
            inside(&short),
            "the whole name leaves the tile's inset: {short:?}"
        );
    }
}
