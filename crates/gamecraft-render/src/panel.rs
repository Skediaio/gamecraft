//! A panel of rows drawn over the frame beside the world: a title, headings, lines and rows
//! that take a click, chips and the journal line of the game master's screen. It is data:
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
}

impl PanelRow {
    /// Whether a click on the row is the row's.
    pub fn takes_click(&self) -> bool {
        match &self.kind {
            PanelRowKind::Choice { .. } | PanelRowKind::Chip { click: true, .. } => true,
            PanelRowKind::Heading
            | PanelRowKind::Line
            | PanelRowKind::Field
            | PanelRowKind::Chip { .. }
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
// the right, a control that fits between them, and one that does not takes the second line.

/// How wide the value of a control row is, `detail`, at most two fifths of the row.
fn detail_w(width: f32, caps: f32, detail: &str) -> f32 {
    text_w(detail, caps).min(width * 0.4)
}

/// The label's width: its text, cut where the value begins, with a gap between the two.
fn label_w(width: f32, caps: f32, label: &str, detail: &str) -> f32 {
    let room = width - detail_w(width, caps, detail) - GAP * caps;
    text_w(label, caps).min(room.max(0.0))
}

/// How many lines a control's row is, `width` being what it has inside the panel's padding:
/// one for a readout; one for a slider, a button or a field that fits beside the label, and
/// two for one that does not (it takes a line of its own under the label); two for a
/// segmented control (the label and its caption, then the segments); [`DIAL_LINES`] for a
/// dial. Whoever lays the panel out gives the row this many times [`CONTROL_LINE`]
/// capitals.
pub fn control_lines(width: f32, caps: f32, label: &str, detail: &str, control: &Control) -> usize {
    let gap = GAP * caps;
    let fits = |need: f32| width - label_w(width, caps, label, detail) - gap >= need;
    match control {
        Control::Readout => 1,
        Control::Slider { .. } => {
            if fits(MIN_BESIDE * caps + gap + detail_w(width, caps, detail)) {
                1
            } else {
                2
            }
        }
        Control::Segmented { .. } => 2,
        Control::Button => {
            if fits(text_w(detail, caps) + BOX_PAD * 2.0 * caps) {
                1
            } else {
                2
            }
        }
        Control::Field { .. } => {
            let room = width - text_w(label, caps).min(width * 0.6) - gap;
            if room >= MIN_BESIDE * caps { 1 } else { 2 }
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

/// A slider's track in its row: the whole line it lies on, so a press anywhere along it is
/// the slider's ([`share_at`] reads the pointer's place on it). Beside the label when it
/// fits between the label and the value, on the second line otherwise.
pub fn track(area: &Area, caps: f32, label: &str, detail: &str) -> Area {
    let slider = Control::Slider {
        share: 0.0,
        drag: false,
    };
    let lines = control_lines(area.w, caps, label, detail, &slider);
    let line = line_of(area, lines, lines);
    let left = area.x + ROW_END * caps;
    let right = area.x + area.w - ROW_END * caps;
    let (x, w) = if lines == 1 {
        let x = left + label_w(area.w, caps, label, detail) + GAP * caps;
        (x, right - x - GAP * caps - detail_w(area.w, caps, detail))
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
/// second line, each as wide as its word and its padding; when the words do not fit, the
/// segments share the width. Empty for none.
pub fn segments(area: &Area, caps: f32, segments: &[String]) -> Vec<Area> {
    if segments.is_empty() {
        return Vec::new();
    }
    let line = line_of(area, 2, 2);
    let left = area.x + ROW_END * caps;
    let width = (area.x + area.w - ROW_END * caps - left).max(0.0);
    let natural: Vec<f32> = segments
        .iter()
        .map(|s| text_w(s, caps) + SEGMENT_PAD * 2.0 * caps)
        .collect();
    let total: f32 = natural.iter().sum();
    let widths = if total <= width {
        natural
    } else {
        vec![width / segments.len() as f32; segments.len()]
    };
    let mut x = left;
    widths
        .into_iter()
        .map(|w| {
            let area = Area {
                x,
                y: line.y,
                w,
                h: line.h,
            };
            x += w;
            area
        })
        .collect()
}

/// A button's box in its row: at the right of its first line, wide as its word and its
/// padding; on the second line when the label leaves no room.
pub fn button_box(area: &Area, caps: f32, label: &str, word: &str) -> Area {
    let lines = control_lines(area.w, caps, label, word, &Control::Button);
    let line = line_of(area, lines, lines);
    let w = text_w(word, caps) + BOX_PAD * 2.0 * caps;
    let h = line.h.min(caps * 1.8);
    Area {
        x: area.x + area.w - ROW_END * caps - w,
        y: line.y + (line.h - h) * 0.5,
        w,
        h,
    }
}

/// A field's box in its row: from its label to the row's end on the first line, or across
/// the second when the label leaves no room beside it.
pub fn field_box(area: &Area, caps: f32, label: &str) -> Area {
    let field = Control::Field { caret: None };
    let lines = control_lines(area.w, caps, label, "", &field);
    let line = line_of(area, lines, lines);
    let left = area.x + ROW_END * caps;
    let right = area.x + area.w - ROW_END * caps;
    let x = if lines == 1 {
        left + text_w(label, caps).min(area.w * 0.6) + GAP * caps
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
    let g = crate::inventory::cut_capped(painter, word, caps, ink, room.max(0.0), usize::MAX);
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
    let lines = control_lines(area.w, caps, &row.text, &row.detail, control) as f32;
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
    let label = |ink: egui::Color32| {
        text_at(
            painter,
            &row.text,
            (left, mid1),
            caps,
            ink,
            label_w(area.w, caps, &row.text, &row.detail),
        )
    };
    match control {
        Control::Readout => {
            label(dim);
            text_right_cut(
                painter,
                &row.detail,
                (right, mid1),
                caps,
                text,
                area.w * 0.5,
            );
        }
        Control::Slider { share, drag } => {
            label(text);
            text_right_cut(
                painter,
                &row.detail,
                (right, mid1),
                caps,
                if *drag { text } else { dim },
                detail_w(area.w, caps, &row.detail),
            );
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
                text_right_cut(painter, &row.detail, (right, mid1), caps, dim, area.w * 0.5);
            }
            let areas = segments(&area, caps, words);
            if let (Some(first), Some(last)) = (areas.first(), areas.last()) {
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
        Control::Button => {
            label(text);
            let b = button_box(&area, caps, &row.text, &row.detail);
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

/// Draws the panels on the picture.
pub fn paint(painter: &egui::Painter, frame: &PanelFrame, theme: &Theme) {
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
                PanelRowKind::Chip { key, dim: out, .. } => {
                    if hovered && !*out && row.takes_click() {
                        painter.rect_filled(row.area.rect(), round, role(Role::Objective, 0.16));
                    }
                    let ink = if *out { dim } else { text };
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
                        let g =
                            crate::inventory::galley_capped(painter, key, caps, ink, usize::MAX);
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
        // A readout is one line; a slider that fits between its label and its value is too.
        assert_eq!(
            control_lines(wide, caps, "Health", "95 of 100", &Control::Readout),
            1
        );
        assert_eq!(
            control_lines(wide, caps, "Health", "95 of 100", &slider(0.5)),
            1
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
        // dial three.
        assert_eq!(control_lines(wide, caps, "Order", "", &segmented), 2);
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
        let t = track(&row, caps, "Health", "95 of 100");
        assert!(
            t.x > row.x + text_w("Health", caps)
                && t.x + t.w < row.x + row.w - text_w("95 of 100", caps),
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
        // padding, the last inside the row, all on the second line.
        let words = ["none", "line", "wedge", "column"].map(String::from);
        let seg = Area {
            h: CONTROL_LINE * caps * 2.0,
            ..row
        };
        let areas = segments(&seg, caps, &words);
        assert_eq!(areas.len(), 4);
        assert!(
            (areas[0].x - (seg.x + ROW_END * caps)).abs() < 0.01,
            "{:?}",
            areas[0]
        );
        for pair in areas.windows(2) {
            assert!((pair[0].x + pair[0].w - pair[1].x).abs() < 0.01, "{pair:?}");
            assert!(pair[0].y >= seg.y + CONTROL_LINE * caps, "{pair:?}");
        }
        let last = areas[3];
        assert!(
            last.x + last.w <= seg.x + seg.w - ROW_END * caps + 0.01,
            "{last:?}"
        );
        assert!(areas[0].w > areas[1].w, "a longer word is a wider segment");
        // Too narrow for the words: the segments share the width, none past the row's end.
        let short = Area { w: 100.0, ..seg };
        let shared = segments(&short, caps, &words);
        assert!(
            shared[3].x + shared[3].w <= short.x + short.w - ROW_END * caps + 0.01,
            "{shared:?}"
        );
        assert!((shared[0].w - shared[3].w).abs() < 0.01, "{shared:?}");
        // A button at the right of its line, a field from its label to the row's end.
        let b = button_box(&row, caps, "Timer `bell`", "start");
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
}
