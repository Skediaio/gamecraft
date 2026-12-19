//! A panel of rows drawn over the frame beside the world: a title, headings, lines, rows
//! that take a click, tiles (a square picture with its name under it), chips and the journal
//! line of the game master's screen. It is data:
//! whoever shows the panel (the game master's mode of the window, `gamecraft-gm`) lays it out
//! in pixels without a painter, measuring every text with the fonts that draw it (a
//! [`Measure`]; the renderer's [`crate::menu::EguiMeasure`] before any frame is drawn), and
//! hit-tests the same rectangles ([`PanelFrame::hit`]); [`paint`] draws exactly those under
//! the [`Theme`], within the rectangles it is given. A control row's label and value wrap
//! where they do not fit and are never cut ([`Stack`], [`wrap_lines`]); a text a host sized
//! without a measure (a strip's segment, a tile's name) is cut with an ellipsis, never
//! shrunk. Unlike a menu it does not dim or cover the picture: the world stays in view and
//! takes the clicks beside it.
//!
//! A panel whose `title` is empty is a **strip**: the top strip and the bottom band of the
//! screen, square, with no title band, whose rows lie anywhere in it (segments side by side,
//! chips from the left, the take-back chips from the right).
//!
//! The **controls** of the inspector, the world panel and the sides panel
//! (`docs/design/game-master-ui.md`, §4) are rows of the kind [`PanelRowKind::Control`]: a
//! slider, a segmented control, a relation row (two sides and a segmented control), a button, a
//! text field, a dial with a slider beside it, or a readout, and the one the keys act on wears
//! the focus ring. A control's parts (a slider's track, a segment, a button, a field, a dial)
//! are placed by the functions here from the row's rectangle alone, with the same measure of
//! a text's width (each takes a [`Measure`]: the painter its own, the mode the fonts the
//! window hands it), so the mode, which has no painter, hit-tests the very rectangles
//! [`paint`] draws; how many lines a row is, [`control_lines`] says, and whoever lays the panel
//! out gives it that height.

use crate::inventory::{Area, color32, text_at, text_right_cut, title_at};
use crate::menu::Measure;
use crate::overlay::{Hue, Outline, outline_shape};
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
/// The least capitals a text of a panel is drawn in, in pixels. The shares of a row's capitals
/// (a heading's and a chip's note's 0.8, a tile's name's 0.9, a relation's chips'
/// [`RELATION_CAPS`]) are raised to it on a short frame ([`shrunk`]), and the layout counts
/// their widths there. The mode's own least (`gamecraft_gm::MIN_CAPS_PX`) is this one.
pub const MIN_CAPS_PX: f32 = 9.0;
/// A chip's key frame: how tall it is, in capitals (the HUD's prompt draws its key so), how
/// much room its text has on each side, and the gap between it and the verb.
const KEY_FRAME: f32 = 1.9;
const KEY_PAD: f32 = 0.25;
const KEY_GAP: f32 = 0.4;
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
/// Room at the ends of a control row and of the head of the left panel, inside a segment, a
/// button and a field, in capitals; the gaps between a label, its control and its value.
pub const ROW_END: f32 = 0.15;
const BOX_PAD: f32 = 0.5;
const SEGMENT_PAD: f32 = 0.2;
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
/// A line of a wrapped row (the keys panel's rows) and of a panel's foot line, in capitals:
/// whoever lays the panel out gives the row this times its lines ([`wrap_lines`]).
pub const WRAP_LINE: f32 = 1.6;
/// The most lines a panel's foot line is given: a longer sentence is cut on its last.
pub const FOOT_LINES: usize = 3;
/// A line of the head of the left panel, in capitals: a control's line, so that each of its
/// buttons is as tall as a segment of a segmented control and as a chip's key frame in the
/// band ([`KEY_FRAME`], in the same capitals), with its key frame ([`HEAD_KEY`]) a little
/// under it. The head is drawn in the strip's capitals (`PanelRowKind::Head`), a little
/// smaller than the panel's rows.
pub const HEAD_LINE: f32 = CONTROL_LINE;
/// The head's key frame, a side's swatch and a row's `×`, in capitals.
const HEAD_KEY: f32 = 1.6;
/// The room between two of the head's buttons on a line, in capitals: a segment's padding
/// ([`SEGMENT_PAD`]), as much as inside each button, so that no two buttons touch and two
/// words of different buttons never stand closer than in a segmented control.
const HEAD_GAP: f32 = SEGMENT_PAD;
const SWATCH: f32 = 1.3;
const CROSS: f32 = 1.6;
/// A relation row's parts, in capitals: its swatches, a little smaller than a side's own in
/// its row so that two fit beside the names; the room between a swatch and its name, between
/// the two sides and between the pair and the row's caption.
const RELATION_SWATCH: f32 = 1.1;
const SWATCH_GAP: f32 = 0.25;
const SIDE_GAP: f32 = 0.4;
const RELATION_GAP: f32 = 0.4;
/// How tall the capitals of a relation row's segments are, as a share of its row's: a
/// relation's chips are drawn smaller than a segmented control's, so that the three of the
/// sides panel (friends, neutral, enemies) share one line where a segmented control's wrap
/// (at 960 x 540 "enemies" took a line of its own, batch20). The least share at which the
/// words are still nine pixels at 960 x 540 (11.88 x 0.8 = 9.5). On a shorter frame the share
/// is raised to [`MIN_CAPS_PX`] ([`shrunk`]): at 640 x 360 the chips are the row's own nine
/// pixels, and where the three do not fit one line there they stack.
pub const RELATION_CAPS: f32 = 0.8;

/// The capitals a text is drawn in at `share` of its row's `caps`, never under [`MIN_CAPS_PX`].
pub fn shrunk(caps: f32, share: f32) -> f32 {
    (caps * share).max(MIN_CAPS_PX)
}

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
    /// The head of the left panel: its panels as segments side by side, each with its key
    /// where the host binds one, over as many lines of [`HEAD_LINE`] capitals as they take
    /// ([`head_lines`]: two and two rather than three and one); `lit` the panel that is open.
    /// A click on a segment opens or closes its panel.
    Head {
        /// The segments, from the left.
        segments: Vec<HeadSegment>,
        /// The one open.
        lit: Option<usize>,
        /// The capitals its words and keys are drawn in: the strip's, as the mode lays the
        /// head out (the head is the panel's chrome).
        caps: f32,
    },
    /// A line whose words wrap over as many lines of [`WRAP_LINE`] capitals as its row is
    /// tall, whole wherever they fit ([`wrapped_lines`]): its `detail` (a key cap) stands at
    /// the right of the first line, which is shorter for it; the lines under it run the whole
    /// width.
    Wrapped,
    /// The foot line of a panel: `text` says what a hover would do, wrapped over the row's
    /// lines and cut with an ellipsis on the last; `warning`: a refusal, in the `warning`
    /// role.
    Foot {
        /// Whether it is a refusal.
        warning: bool,
    },
}

/// One segment of the head of the left panel ([`PanelRowKind::Head`]).
#[derive(Clone, Debug, PartialEq)]
pub struct HeadSegment {
    /// The key as the host binds the panel's action (`I`); empty where none is bound.
    pub key: String,
    /// The panel's word, in the language in use.
    pub word: String,
}

/// One side of a relation row ([`Control::Relation`]): its name as the side's own row says
/// it, a shorter one for a row too narrow for both names, and the colour and the outline of
/// its swatch, as the badges wear them.
#[derive(Clone, Debug, PartialEq)]
pub struct SideMark {
    /// The side's name.
    pub name: String,
    /// Its short name.
    pub short: String,
    /// The side's colour, as the badges wear it.
    pub hue: Hue,
    /// The side's outline, as the badges wear it.
    pub outline: Outline,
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
    /// How two sides stand to each other (the sides panel's relation rows): the label line is
    /// the two sides, each a swatch of its colour in the shape of its outline and its name
    /// ([`SideMark`]), their short names where the pair is long and never cut, with the row's
    /// `detail` at its right where there is room; the segments of a segmented control sit under
    /// it from the second line on, as many lines as they need, drawn smaller than a segmented
    /// control's ([`RELATION_CAPS`], [`relation_segments`]). With no segments (a pair with no
    /// side, which has no relation to set) it is the label line alone, and nothing to click.
    Relation {
        /// The first side.
        first: SideMark,
        /// The second side.
        second: SideMark,
        /// The segments' words, from the left; empty for a pair with nothing to set.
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
    /// A side of the world: a readout with a swatch of the side's colour in the shape of its
    /// outline before its label ([`swatch`]); a click selects the side's characters.
    Side {
        /// The side's colour, as the badges wear it.
        hue: Hue,
        /// The side's outline, as the badges wear it.
        outline: Outline,
    },
    /// A waiting order: its label, and a `×` at the right of its row ([`cross_box`]) that
    /// takes the order off.
    Cross,
}

/// How many lines a tile's name takes under its picture: the name is centred inside the
/// picture's inset of a tile `tile_w` wide, a line [`TILE_NAME`] capitals tall and the words
/// 0.9 of the tile's capitals (raised to [`MIN_CAPS_PX`]), wrapped whole, as the font draws
/// them (`m`). A host makes the tile that many lines tall under its picture.
pub fn tile_name_lines(m: &dyn Measure, tile_w: f32, caps: f32, name: &str) -> usize {
    let room = (clean(tile_w) - TILE_INSET * caps * 2.0).max(0.0);
    wrap_lines(m, name, room, shrunk(caps, 0.9), usize::MAX)
        .len()
        .max(1)
}

/// How many lines a row of a label and its value takes in a row `width` wide, as the font
/// draws them (`m`): one where they stand beside each other, and one for each line the
/// value takes under the label otherwise ([`Stack::of`]). A host sizes the row with it.
pub fn line_lines(m: &dyn Measure, width: f32, caps: f32, label: &str, value: &str) -> usize {
    Stack::of(m, width, caps, label, value).lines()
}

impl Control {
    /// Whether a click on the control is the control's (a readout only says something, and so
    /// does a relation with no segment).
    pub fn takes_click(&self) -> bool {
        match self {
            Control::Readout => false,
            Control::Relation { segments, .. } => !segments.is_empty(),
            _ => true,
        }
    }

    /// The segments of the control in a row of `area` with capitals `caps`, its label and its
    /// value laid out as the font draws them (`m`): a segmented control's ([`segments`]), a
    /// relation's, drawn smaller ([`relation_segments`]); none for every other control. The
    /// mode hit-tests the very rectangles [`paint`] draws.
    pub fn segments_in(
        &self,
        m: &dyn Measure,
        area: &Area,
        caps: f32,
        label: &str,
        detail: &str,
    ) -> Vec<Area> {
        match self {
            Control::Segmented {
                segments: words, ..
            } => segments(m, area, caps, label, detail, words),
            Control::Relation {
                segments: words, ..
            } => relation_segments(m, area, caps, words),
            _ => Vec::new(),
        }
    }

    /// Whether the keys act on it (the focus ring comes to it): the same, a readout and a
    /// relation with nothing to set excepted.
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
            | PanelRowKind::Chosen { click: true, .. }
            | PanelRowKind::Head { .. } => true,
            PanelRowKind::Heading
            | PanelRowKind::Line
            | PanelRowKind::Warning
            | PanelRowKind::Wrapped
            | PanelRowKind::Foot { .. }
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
// take a control's parts from these functions with the same [`Measure`] (the fonts that draw
// the words), so they agree to the pixel. A control row is [`CONTROL_LINE`] capitals a line.
// Its first lines are the label's ([`Stack`]): the value at the right of the label's last line
// where it fits beside it, else under the label, each wrapped where it is wider than the row,
// so neither is cut; a control that does not fit on the label's line takes the line under
// the value's.

/// A width to lay out in: the one given, or a hair's breadth for none.
fn clean(width: f32) -> f32 {
    if width.is_finite() && width > 0.0 {
        width
    } else {
        1.0
    }
}

/// What a control row `width` wide has inside its ends ([`ROW_END`]): where its words, its
/// parts and its segments are laid out and drawn.
fn inner_w(width: f32, caps: f32) -> f32 {
    (clean(width) - ROW_END * caps * 2.0).max(0.0)
}

/// How the label of a control row and its value share the row's first lines ([`Stack::of`]):
/// the value at the right of the label's last line where it fits beside it, else the lines
/// under the label; each wrapped where it is wider than the row, so neither is ever cut.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    /// The label's lines, from the row's first; empty for no label.
    pub label: Vec<String>,
    /// Whether the value stands at the right of the label's last line.
    pub beside: bool,
    /// The value's lines: the one beside the label, or those under it; empty for no value.
    pub value: Vec<String>,
}

impl Stack {
    /// How `label` and `value` share the first lines of a row `width` wide with capitals
    /// `caps`, as the font draws them (`m`): beside each other where the label, the gap and
    /// the value fit the row, else the value under the label; a label or a value wider than
    /// the row wraps.
    pub fn of(m: &dyn Measure, width: f32, caps: f32, label: &str, value: &str) -> Stack {
        let width = clean(width);
        let label = wrap_lines(m, label, width, caps, usize::MAX);
        // The value stands beside the label where it fits after its last line.
        let last_w = label.last().map_or(0.0, |line| m.width(line, caps));
        let beside = value.is_empty() || last_w + GAP * caps + m.width(value, caps) <= width;
        let value = if value.is_empty() {
            Vec::new()
        } else if beside {
            vec![value.to_owned()]
        } else {
            wrap_lines(m, value, width, caps, usize::MAX)
        };
        Stack {
            label,
            beside,
            value,
        }
    }

    /// How many lines the label takes, one at least.
    pub fn label_lines(&self) -> usize {
        self.label.len().max(1)
    }

    /// The line the value stands on, counted from one: the label's last where it is beside
    /// it, else the one under the label.
    pub fn value_line(&self) -> usize {
        if self.beside {
            self.label_lines()
        } else {
            self.label_lines() + 1
        }
    }

    /// How many lines the label and the value take together, one at least.
    pub fn lines(&self) -> usize {
        self.label_lines() + if self.beside { 0 } else { self.value.len() }
    }

    /// How wide the label's last line is, as the font draws it with capitals `caps`.
    pub fn last_w(&self, m: &dyn Measure, caps: f32) -> f32 {
        self.label.last().map_or(0.0, |line| m.width(line, caps))
    }
}

/// Whether the label's last line of `stack` in a row `width` wide leaves room for a part
/// `need` wide beside it, after the gap.
fn last_leaves(m: &dyn Measure, width: f32, caps: f32, stack: &Stack, need: f32) -> bool {
    stack.last_w(m, caps) + GAP * caps + need <= clean(width)
}

/// Whether a slider's track (or a step's boxes) lies on the label's line in a row `width`
/// wide: the value is beside the label there, and the label, the track ([`MIN_BESIDE`] at
/// least), the value and their gaps fit the line.
fn track_beside(m: &dyn Measure, width: f32, caps: f32, label: &str, detail: &str) -> bool {
    let width = clean(width);
    let value = if detail.is_empty() {
        0.0
    } else {
        m.width(detail, caps) + GAP * caps
    };
    m.width(label, caps) + GAP * caps + MIN_BESIDE * caps + GAP * caps + value <= width
}

/// The width a label and its value have in a side's row, after its swatch.
fn side_room(width: f32, caps: f32) -> f32 {
    (width - SWATCH * caps - GAP * 0.5 * caps).max(0.0)
}

/// The lines the segments of a segmented control take in a row `width` wide inside the row's
/// ends: as many as its words need, side by side in their order, a segment never wider than
/// the row; none for none.
pub fn segment_lines(m: &dyn Measure, width: f32, word_caps: f32, segments: &[String]) -> usize {
    // More than a line's worth at the start, so that the first word opens the first line.
    let mut lines = 0;
    let mut used = width + 1.0;
    for word in segments {
        let w = segment_w(m, width, word_caps, word);
        if used + w > width + 0.01 {
            lines += 1;
            used = 0.0;
        }
        used += w;
    }
    lines
}

/// A segment's width: its word as the font draws it with capitals `word_caps` and its
/// padding, and never wider than the row (`width`, inside its ends).
fn segment_w(m: &dyn Measure, width: f32, word_caps: f32, word: &str) -> f32 {
    (m.width(word, word_caps) + SEGMENT_PAD * 2.0 * word_caps).min(clean(width))
}

/// How many lines a control's row is, `width` being what it has inside the panel's padding,
/// with its label and its value as the font draws them (`m`): a readout and a side are the
/// lines of their label and their value ([`Stack`]); a slider, a step, a button, a field and
/// a cross add a line when their part does not fit on the label's last line; a segmented
/// control adds the lines of its segments, and a relation row the lines of its chips (smaller,
/// [`RELATION_CAPS`]); a dial adds two ([`DIAL_LINES`] with a value beside the label).
/// Whoever lays the panel out gives the row this many times [`CONTROL_LINE`] capitals
/// ([`lines_in`] reads it back); the painter and a hit-test take a row's lines from its
/// rectangle, so a value that widens as a slider is dragged never re-lays the row.
pub fn control_lines(
    m: &dyn Measure,
    width: f32,
    caps: f32,
    label: &str,
    detail: &str,
    control: &Control,
) -> usize {
    let inner = inner_w(width, caps);
    let stack = Stack::of(m, inner, caps, label, detail);
    match control {
        Control::Readout => stack.lines(),
        Control::Side { .. } => Stack::of(m, side_room(inner, caps), caps, label, detail).lines(),
        Control::Slider { .. } | Control::Step => {
            stack.lines()
                + usize::from(!(stack.beside && track_beside(m, inner, caps, label, detail)))
        }
        Control::Segmented { segments, .. } => {
            stack.lines() + segment_lines(m, inner, caps, segments)
        }
        Control::Relation { segments, .. } => {
            1 + segment_lines(m, inner, shrunk(caps, RELATION_CAPS), segments)
        }
        Control::Button => {
            let box_w = m.width(detail, caps) + BOX_PAD * 2.0 * caps;
            stack.label_lines() + usize::from(!last_leaves(m, inner, caps, &stack, box_w))
        }
        Control::Field { .. } => {
            stack.label_lines()
                + usize::from(inner - m.width(label, caps) - GAP * caps < MIN_BESIDE * caps)
        }
        Control::Dial { .. } => stack.lines() + DIAL_LINES - 1,
        Control::Cross => {
            let cross_w = CROSS * caps + BOX_PAD * caps;
            stack.label_lines() + usize::from(!last_leaves(m, inner, caps, &stack, cross_w))
        }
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

/// A slider's track in its row: on the label's line, between the label and the value, when
/// it fits there ([`track_beside`]), so a press anywhere along it is the slider's
/// ([`share_at`] reads the pointer's place on it); else across the line under the value.
pub fn track(m: &dyn Measure, area: &Area, caps: f32, label: &str, detail: &str) -> Area {
    let lines = lines_in(area, caps);
    let left = area.x + ROW_END * caps;
    let right = area.x + area.w - ROW_END * caps;
    let inner = inner_w(area.w, caps);
    let stack = Stack::of(m, inner, caps, label, detail);
    let (x, w, line) = if stack.beside && track_beside(m, inner, caps, label, detail) {
        let x = left + m.width(label, caps) + GAP * caps;
        let value = if detail.is_empty() {
            0.0
        } else {
            m.width(detail, caps) + GAP * caps
        };
        (x, right - x - value, line_of(area, 1, lines))
    } else {
        let line = line_of(area, (stack.lines() + 1).min(lines), lines);
        (left, right - left, line)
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

/// The segments of a segmented control in its row: side by side from the row's left on the
/// line after its label and its caption ([`Stack`]), each as wide as its word and its
/// padding, wrapped to the next line when the next word does not fit ([`segment_lines`]).
/// Empty for none.
pub fn segments(
    m: &dyn Measure,
    area: &Area,
    caps: f32,
    label: &str,
    detail: &str,
    segments: &[String],
) -> Vec<Area> {
    let from = Stack::of(m, inner_w(area.w, caps), caps, label, detail).lines() + 1;
    segments_at(m, area, caps, caps, from, segments)
}

/// The segments of a relation row in its row: as a segmented control's, from its second line
/// (the first is the pair's), but sized by their own smaller capitals ([`RELATION_CAPS`]
/// times the row's, never under [`MIN_CAPS_PX`]): a chip is as wide as its word and its
/// padding at that size, as tall, and centred on its line.
pub fn relation_segments(
    m: &dyn Measure,
    area: &Area,
    caps: f32,
    segments: &[String],
) -> Vec<Area> {
    segments_at(m, area, caps, shrunk(caps, RELATION_CAPS), 2, segments)
}

/// The segments of a control in its row, its words drawn with capitals `word_caps` in a row
/// whose line is `caps` tall, from its `from`th line on: a segment's box is as tall as its
/// words are big, in share of the line, and lies centred on the line.
fn segments_at(
    m: &dyn Measure,
    area: &Area,
    caps: f32,
    word_caps: f32,
    from: usize,
    segments: &[String],
) -> Vec<Area> {
    let lines = lines_in(area, caps);
    let left = area.x + ROW_END * caps;
    let width = inner_w(area.w, caps);
    let share = if caps.is_finite() && caps > 0.0 && word_caps.is_finite() {
        (word_caps / caps).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut line = from.max(1);
    let mut used = 0.0;
    segments
        .iter()
        .map(|word| {
            let w = segment_w(m, width, word_caps, word);
            if used > 0.0 && used + w > width + 0.01 {
                line += 1;
                used = 0.0;
            }
            let on = line_of(area, line.min(lines), lines);
            let h = on.h * share;
            let area = Area {
                x: left + used,
                y: on.y + (on.h - h) * 0.5,
                w,
                h,
            };
            used += w;
            area
        })
        .collect()
}

/// How a relation row's pair is named on its label line ([`relation_layout`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RelationLayout {
    /// Whether the sides are named shortly: the row is too narrow for both names and the
    /// row's caption beside each other.
    pub short: bool,
}

/// How wide the two sides of a relation are on their line, their swatches and their names
/// (short, or as [`SideMark::name`] says them), in capitals `caps`, as the font draws them.
fn pair_w(m: &dyn Measure, caps: f32, first: &SideMark, second: &SideMark, short: bool) -> f32 {
    let name = |mark: &SideMark| m.width(if short { &mark.short } else { &mark.name }, caps);
    RELATION_SWATCH * caps * 2.0
        + SWATCH_GAP * caps * 2.0
        + SIDE_GAP * caps
        + name(first)
        + name(second)
}

/// How a relation row's pair is named on its label line in a row `width` wide inside its
/// ends: with both sides' names where they and the row's `caption` (its `detail`) fit beside
/// each other, else with their short names. A name is never cut: where even the short names
/// leave the caption no room, the caption goes (it only repeats the lit segment) and the
/// names stay whole.
pub fn relation_layout(
    m: &dyn Measure,
    width: f32,
    caps: f32,
    caption: &str,
    first: &SideMark,
    second: &SideMark,
) -> RelationLayout {
    let inner = inner_w(width, caps);
    let whole = pair_w(m, caps, first, second, false);
    let with_caption = |pair: f32| pair + RELATION_GAP * caps + m.width(caption, caps) <= inner;
    let short = if with_caption(whole) {
        false
    } else if with_caption(pair_w(m, caps, first, second, true)) {
        true
    } else {
        // The caption goes: the names are whole where the pair alone fits the line.
        whole > inner
    };
    RelationLayout { short }
}

/// Whether the row's caption has room beside the pair on its label line, whole: it is drawn
/// whole or not at all, as it only repeats the lit segment ([`relation_layout`]).
fn caption_fits(
    m: &dyn Measure,
    width: f32,
    caps: f32,
    caption: &str,
    first: &SideMark,
    second: &SideMark,
) -> bool {
    let inner = inner_w(width, caps);
    let laid = relation_layout(m, width, caps, caption, first, second);
    pair_w(m, caps, first, second, laid.short) + RELATION_GAP * caps + m.width(caption, caps)
        <= inner
}

/// Where a relation row's two swatches are drawn ([`Control::Relation`]): squares of
/// [`RELATION_SWATCH`] capitals on the row's first line, the first at the row's left, the
/// second after the first side's name, as [`relation_layout`] names it for the row's `caption`.
pub fn relation_swatches(
    m: &dyn Measure,
    area: &Area,
    caps: f32,
    caption: &str,
    first: &SideMark,
    second: &SideMark,
) -> [Area; 2] {
    let laid = relation_layout(m, area.w, caps, caption, first, second);
    let side = RELATION_SWATCH * caps;
    let mid1 = area.y + (area.h / lines_in(area, caps).max(1) as f32) * 0.5;
    let name = m.width(
        if laid.short {
            &first.short
        } else {
            &first.name
        },
        caps,
    );
    let x = area.x + ROW_END * caps;
    [
        Area {
            x,
            y: mid1 - side * 0.5,
            w: side,
            h: side,
        },
        Area {
            x: x + side + SWATCH_GAP * caps + name + SIDE_GAP * caps,
            y: mid1 - side * 0.5,
            w: side,
            h: side,
        },
    ]
}

/// A step's two boxes in its row, `−` and `+`, squares of [`STEP_SIDE`] capitals: where a
/// slider's track is when the row is one line (the `−` at its left end, the `+` at
/// its right), and at the right of the last line otherwise.
pub fn step_boxes(
    m: &dyn Measure,
    area: &Area,
    caps: f32,
    label: &str,
    detail: &str,
) -> (Area, Area) {
    let lines = lines_in(area, caps);
    let inner = inner_w(area.w, caps);
    let on_first = Stack::of(m, inner, caps, label, detail).beside
        && track_beside(m, inner, caps, label, detail);
    let line = line_of(area, if on_first { 1 } else { lines }, lines);
    let side = line.h.min(caps * STEP_SIDE);
    let y = line.y + (line.h - side) * 0.5;
    let (x_less, x_more) = if on_first {
        let t = track(m, area, caps, label, detail);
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

/// A button's box in its row: at the right of its label's last line where it fits beside the
/// label, else of the line under the label (which is the row's lines), wide as its word and
/// its padding.
pub fn button_box(m: &dyn Measure, area: &Area, caps: f32, label: &str, word: &str) -> Area {
    let lines = lines_in(area, caps);
    let inner = inner_w(area.w, caps);
    let stack = Stack::of(m, inner, caps, label, "");
    let w = m.width(word, caps) + BOX_PAD * 2.0 * caps;
    let on = if last_leaves(m, inner, caps, &stack, w) {
        stack.label_lines()
    } else {
        stack.label_lines() + 1
    };
    let line = line_of(area, on.min(lines), lines);
    let h = line.h.min(caps * 1.8);
    Area {
        x: area.x + area.w - ROW_END * caps - w,
        y: line.y + (line.h - h) * 0.5,
        w,
        h,
    }
}

/// A field's box in its row: from its label to the row's end on the first line, or across
/// the line under the label when the label leaves no room beside it.
pub fn field_box(m: &dyn Measure, area: &Area, caps: f32, label: &str) -> Area {
    let lines = lines_in(area, caps);
    let inner = inner_w(area.w, caps);
    let stack = Stack::of(m, inner, caps, label, "");
    let on_first = inner - m.width(label, caps) - GAP * caps >= MIN_BESIDE * caps;
    let line = line_of(
        area,
        if on_first {
            1
        } else {
            (stack.label_lines() + 1).min(lines)
        },
        lines,
    );
    let left = area.x + ROW_END * caps;
    let right = area.x + area.w - ROW_END * caps;
    let x = if on_first {
        left + m.width(label, caps) + GAP * caps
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

/// The parts of a dial's row: the slider's track, across the line under the label and its
/// value ([`Stack`]), in the room the dial leaves, and the dial itself, a square at the right
/// of the row.
pub fn dial_parts(
    m: &dyn Measure,
    area: &Area,
    caps: f32,
    label: &str,
    detail: &str,
) -> (Area, Area) {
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
    let room = (dial.x - GAP * caps - left).max(0.0);
    let stack = Stack::of(m, room, caps, label, detail);
    let lines = lines_in(area, caps);
    let line = line_of(area, (stack.lines() + 1).min(lines), lines);
    let track = Area {
        x: left,
        y: line.y,
        w: room,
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
    let g = if whole.size().x > room + 0.5 {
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
/// The words are laid out as the font draws them (the painter measures them, [`Stack`]): the
/// value at the right of the label's last line where it fits beside it, else under the label,
/// each wrapped where it is wider than the row, so neither is ever cut.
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
    let m: &dyn Measure = painter;
    let lines = lines_in(&area, caps);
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
    let inner = inner_w(area.w, caps);
    // The room the label and the value have: the row's inside its ends, less a side's swatch
    // or a dial's square; `label_x` is where the label starts, `value_right` where the value
    // ends.
    let (stack, label_x, value_right, room) = match control {
        Control::Side { .. } => {
            let room = side_room(inner, caps);
            let s = swatch(&area, caps);
            (
                Stack::of(m, room, caps, &row.text, &row.detail),
                s.x + s.w + GAP * 0.5 * caps,
                right,
                room,
            )
        }
        Control::Dial { .. } => {
            let (_, d) = dial_parts(m, &area, caps, &row.text, &row.detail);
            let room = (d.x - GAP * caps - left).max(0.0);
            (
                Stack::of(m, room, caps, &row.text, &row.detail),
                left,
                d.x - GAP * caps,
                room,
            )
        }
        _ => (
            Stack::of(m, inner, caps, &row.text, &row.detail),
            left,
            right,
            inner,
        ),
    };
    // The label's lines, whole, from the row's first line.
    let label = |ink: egui::Color32| {
        for (k, line) in stack.label.iter().enumerate() {
            let on = line_of(&area, k + 1, lines);
            text_at(painter, line, (label_x, on.centre()[1]), caps, ink, room);
        }
    };
    // The value: at the right of the label's last line where it is beside it, else its lines
    // under the label, at the right of the room. (A line is laid out to the width it was
    // wrapped at; the text is not cut for a rounding of that sum.)
    let value = |ink: egui::Color32| {
        if stack.beside {
            let on = line_of(&area, stack.value_line().min(lines), lines);
            let w = (room - stack.last_w(m, caps) - GAP * caps).max(0.0);
            text_right_cut(
                painter,
                &row.detail,
                (value_right, on.centre()[1]),
                caps,
                ink,
                w,
            );
        } else {
            for (k, line) in stack.value.iter().enumerate() {
                let on = line_of(&area, (stack.label_lines() + k + 1).min(lines), lines);
                text_right_cut(
                    painter,
                    line,
                    (value_right, on.centre()[1]),
                    caps,
                    ink,
                    room,
                );
            }
        }
    };
    match control {
        Control::Readout => {
            label(dim);
            value(text);
        }
        Control::Side { hue, outline } => {
            // The swatch of the side's colour in the shape of its outline, then the label and
            // the value as a readout's, in the room after it.
            let s = swatch(&area, caps);
            let [r, g, b] = hue.color(theme.palette);
            outline_shape(
                painter,
                *outline,
                s,
                0.0,
                Some(color32([r, g, b, 1.0], 1.0)),
                Some((dim, FRAME)),
            );
            label(text);
            value(text);
        }
        Control::Cross => {
            label(text);
            let b = cross_box(m, &area, caps, &row.text);
            let over = at.is_some_and(|p| b.contains(p));
            if over {
                painter.rect_filled(b.rect(), round, role(Role::Warning, 0.25));
            }
            painter.rect_stroke(
                b.rect(),
                round,
                egui::Stroke::new(FRAME, dim),
                egui::StrokeKind::Inside,
            );
            word_centred(
                painter,
                "\u{d7}",
                &b,
                caps,
                b.w,
                if over { role(Role::Warning, 1.0) } else { text },
            );
        }
        Control::Slider { share, drag } => {
            label(text);
            value(if *drag { text } else { dim });
            draw_track(
                painter,
                &track(m, &area, caps, &row.text, &row.detail),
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
            value(dim);
            let areas = segments(m, &area, caps, &row.text, &row.detail, words);
            draw_segments(
                painter, &areas, words, *lit, at, caps, round, text, dim, &role,
            );
        }
        Control::Relation {
            first,
            second,
            segments: words,
            lit,
        } => {
            // The two sides on the label line, each a swatch of its colour in the shape of
            // its outline and its name (shortly where the pair is long, never cut:
            // [`relation_layout`]); the row's caption at the right of the line where it fits
            // whole, as it only repeats the lit segment. The segments under it, from the
            // second line on.
            let laid = relation_layout(m, area.w, caps, &row.detail, first, second);
            let [a, b] = relation_swatches(m, &area, caps, &row.detail, first, second);
            let pair_mid = a.y + a.h * 0.5;
            for (mark, s) in [(first, a), (second, b)] {
                let [r, g, blue] = mark.hue.color(theme.palette);
                outline_shape(
                    painter,
                    mark.outline,
                    s,
                    0.0,
                    Some(color32([r, g, blue, 1.0], 1.0)),
                    Some((dim, FRAME)),
                );
                let name = if laid.short { &mark.short } else { &mark.name };
                text_at(
                    painter,
                    name,
                    (s.x + s.w + SWATCH_GAP * caps, pair_mid),
                    caps,
                    text,
                    m.width(name, caps),
                );
            }
            if !row.detail.is_empty() && caption_fits(m, area.w, caps, &row.detail, first, second) {
                text_right_cut(
                    painter,
                    &row.detail,
                    (right, pair_mid),
                    caps,
                    dim,
                    m.width(&row.detail, caps),
                );
            }
            let areas = relation_segments(m, &area, caps, words);
            draw_segments(
                painter,
                &areas,
                words,
                *lit,
                at,
                shrunk(caps, RELATION_CAPS),
                round,
                text,
                dim,
                &role,
            );
        }
        Control::Step => {
            label(text);
            value(dim);
            let (less, more) = step_boxes(m, &area, caps, &row.text, &row.detail);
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
            let b = button_box(m, &area, caps, &row.text, &row.detail);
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
            let f = field_box(m, &area, caps, &row.text);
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
            let text_room = (f.w - pad * 2.0).max(0.0);
            let chars: Vec<char> = row.detail.chars().collect();
            let widths: Vec<f32> = chars
                .iter()
                .map(|c| m.width(&c.to_string(), caps))
                .collect();
            let mut first = 0;
            let mut rest: f32 = widths.iter().sum();
            while first < chars.len() && rest > text_room {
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
            let (t, d) = dial_parts(m, &area, caps, &row.text, &row.detail);
            label(text);
            value(if *sliding { text } else { dim });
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
            let g = crate::inventory::galley_capped(
                painter,
                &said,
                shrunk(caps, 0.85),
                text,
                usize::MAX,
            );
            painter.galley(
                egui::Pos2::new(c[0] - g.size().x * 0.5, c[1] + caps * 0.2),
                g,
                text,
            );
        }
    }
}

/// The segments of a segmented control or of a relation row over their `areas` (as
/// [`segments`] or [`relation_segments`] places them): a frame round the segments of each line
/// they take, the one in use (`lit`) filled with its word in the `objective` role, a divider
/// between two on a line, and every word centred in its segment with capitals `word_caps` (the
/// row's own, or a relation's smaller ones).
#[allow(clippy::too_many_arguments)]
fn draw_segments(
    painter: &egui::Painter,
    areas: &[Area],
    words: &[String],
    lit: Option<usize>,
    at: Option<[f32; 2]>,
    word_caps: f32,
    round: f32,
    text: egui::Color32,
    dim: egui::Color32,
    role: &dyn Fn(Role, f64) -> egui::Color32,
) {
    // A frame round the segments of each line they take.
    frame_runs(painter, areas, word_caps * 0.15, round, dim);
    for (i, a) in areas.iter().enumerate() {
        let word = words.get(i).map(String::as_str).unwrap_or_default();
        let on = lit == Some(i);
        let over = at.is_some_and(|p| a.contains(p));
        if on {
            painter.rect_filled(a.rect(), round, role(Role::Objective, 0.30));
        } else if over {
            painter.rect_filled(a.rect(), round, text.linear_multiply(0.10));
        }
        if i > 0 {
            painter.line_segment(
                [
                    egui::Pos2::new(a.x, a.y + word_caps * 0.35),
                    egui::Pos2::new(a.x, a.y + a.h - word_caps * 0.35),
                ],
                egui::Stroke::new(FRAME, dim),
            );
        }
        word_centred(
            painter,
            word,
            a,
            word_caps,
            a.w - SEGMENT_PAD * 1.2 * word_caps,
            if on { role(Role::Objective, 1.0) } else { text },
        );
    }
}

/// How wide a chip's key frame is for `key`, as the font draws it (`m`): its text and
/// [`KEY_PAD`] on each side, at least a square of the frame's height.
pub fn key_w(m: &dyn Measure, key: &str, caps: f32) -> f32 {
    (m.width(key, caps) + KEY_PAD * 2.0 * caps).max(KEY_FRAME * caps)
}

/// Draws a chip's words: its key in its frame, its text and its detail, in `ink` for the
/// text and the key, `dim` for the detail ([`PanelRowKind::Chip`], [`PanelRowKind::Chosen`]).
/// Its note is whole, as [`chip_w`] gave it room; the verb has what is left of the chip.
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
    let m: &dyn Measure = painter;
    let x = row.area.x;
    let mut left = x;
    if !key.is_empty() {
        let w = key_w(m, key, caps);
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
    let note_caps = shrunk(caps, 0.8);
    let detail_w = if row.detail.is_empty() {
        0.0
    } else {
        text_right_cut(
            painter,
            &row.detail,
            (right, mid),
            note_caps,
            dim,
            m.width(&row.detail, note_caps),
        )
    };
    text_at(
        painter,
        &row.text,
        (left, mid),
        caps,
        ink,
        (right - left - detail_w - pad * CHIP_NOTE_GAP).max(0.0),
    );
}

/// How wide a chip is, as the font draws it (`m`): its key frame, the gap and its verb, its
/// note at the right (a count, what it takes back) and the insets [`paint`] leaves round
/// them. Whoever lays chips out gives them at least this.
pub fn chip_w(m: &dyn Measure, key: &str, verb: &str, detail: &str, caps: f32) -> f32 {
    let pad = caps * ROW_PAD;
    let key_part = if key.is_empty() {
        0.0
    } else {
        key_w(m, key, caps) + KEY_GAP * caps
    };
    let note = if detail.is_empty() {
        0.0
    } else {
        pad * CHIP_NOTE_GAP + m.width(detail, shrunk(caps, 0.8))
    };
    key_part + m.width(verb, caps) + note + pad * CHIP_RIGHT_INSET
}

/// A frame round the segments of each line of a segmented control or of a head: one
/// rectangle per run of `areas` that shares a line, `inset` pixels inside its top and bottom.
fn frame_runs(painter: &egui::Painter, areas: &[Area], inset: f32, round: f32, dim: egui::Color32) {
    let mut run = 0;
    while run < areas.len() {
        let y = areas.get(run).map_or(0.0, |a| a.y);
        let end = run
            + areas
                .iter()
                .skip(run)
                .take_while(|a| (a.y - y).abs() < 0.01)
                .count();
        if let (Some(first), Some(last)) = (areas.get(run), areas.get(end.saturating_sub(1))) {
            painter.rect_stroke(
                egui::Rect::from_min_max(
                    egui::Pos2::new(first.x, first.y + inset),
                    egui::Pos2::new(last.x + last.w, last.y + last.h - inset),
                ),
                round,
                egui::Stroke::new(FRAME, dim),
                egui::StrokeKind::Inside,
            );
        }
        run = end.max(run + 1);
    }
}

// ---- the head of a panel, lines that wrap and the foot line ----

/// The words a text wraps at, as [`wrap_lines`] breaks it: at its whitespace, a lone `·` kept
/// on the line of the word before it (a line does not open with it); each measured by the
/// font that draws it (`m`) with capitals `caps`.
fn chunks(m: &dyn Measure, text: &str, caps: f32) -> Vec<(String, f32)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut chunks: Vec<(String, f32)> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        // A `·` after a word stays on its line.
        let end = if words.get(i + 1) == Some(&"·") {
            i + 2
        } else {
            i + 1
        };
        let chunk = words.get(i..end).unwrap_or(&[]).join(" ");
        let width = m.width(&chunk, caps);
        chunks.push((chunk, width));
        i = end;
    }
    chunks
}

/// The lines `text` wraps into in a width `width`: word by word, a line breaking before the
/// next word that does not fit (as the font draws it, `m`), a word wider than the width
/// alone on its line, where the painter cuts it. At most `most` lines: what is left stays on
/// the last, where it is cut with an ellipsis. Empty for no word.
pub fn wrap_lines(m: &dyn Measure, text: &str, width: f32, caps: f32, most: usize) -> Vec<String> {
    let width = clean(width);
    let most = most.max(1);
    let space = m.width(" ", caps);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut used = 0.0;
    for (chunk, w) in chunks(m, text, caps) {
        if !line.is_empty() && used + space + w > width {
            if lines.len() + 1 >= most {
                // The last line: the rest of the text stays on it.
                line.push(' ');
                line.push_str(&chunk);
                continue;
            }
            lines.push(std::mem::take(&mut line));
            used = 0.0;
        }
        if !line.is_empty() {
            line.push(' ');
            used += space;
        }
        line.push_str(&chunk);
        used += w;
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// How many lines of [`WRAP_LINE`] capitals a wrapped row or a foot line holds, as whoever
/// laid the panel out sized it; one at least.
pub fn wrapped_in(area: &Area, caps: f32) -> usize {
    let unit = WRAP_LINE * caps;
    if !(area.h.is_finite() && unit.is_finite() && unit > 0.0) {
        return 1;
    }
    ((area.h / unit).round() as usize).max(1)
}

/// The lines `text` wraps into when only its first line is `first_w` wide and the lines under
/// it `width`, as the font draws them (`m`): as [`wrap_lines`] on each, the first line's words
/// taken while they fit. A word wider than the first line but whole on a full one does not go
/// alone on the first to be cut there: the first line stays empty (the key cap's alone) and
/// every word runs over the full width under it; a word wider than the full width is alone on
/// its line, where the painter cuts it. Empty for no word.
pub fn wrap_lines_first(
    m: &dyn Measure,
    text: &str,
    first_w: f32,
    width: f32,
    caps: f32,
) -> Vec<String> {
    let (first_w, width) = (clean(first_w), clean(width));
    let chunks = chunks(m, text, caps);
    if let Some((_, w)) = chunks.first()
        && *w > first_w
        && *w <= width
    {
        let mut lines = vec![String::new()];
        lines.extend(wrap_lines(m, text, width, caps, usize::MAX));
        return lines;
    }
    let space = m.width(" ", caps);
    let mut first = String::new();
    let mut used = 0.0;
    let mut rest: Vec<&str> = Vec::new();
    let mut on_first = true;
    for (chunk, w) in &chunks {
        if on_first && (first.is_empty() || used + space + w <= first_w) {
            if !first.is_empty() {
                first.push(' ');
                used += space;
            }
            first.push_str(chunk);
            used += *w;
        } else {
            on_first = false;
            rest.push(chunk.as_str());
        }
    }
    let mut lines = Vec::new();
    if !first.is_empty() {
        lines.push(first);
    }
    lines.extend(wrap_lines(m, &rest.join(" "), width, caps, usize::MAX));
    lines
}

/// What a wrapped row ([`PanelRowKind::Wrapped`]) shows, as the font draws it (`m`): its
/// text wrapped over the width its detail (a key cap at the right of its first line) leaves on
/// that first line, the lines under it the row's whole width inside its padding
/// ([`wrap_lines_first`]; a first word too wide for that first line leaves it empty); and how
/// wide that detail is, in capitals [`shrunk`] to 0.8 of the row's, cut only where it alone is
/// wider than the row.
pub fn wrapped_lines(
    m: &dyn Measure,
    area: &Area,
    caps: f32,
    text: &str,
    detail: &str,
) -> (Vec<String>, f32) {
    let pad = caps * 0.7;
    let left = area.x + pad * 0.6;
    let right = area.x + area.w - pad * 0.6;
    let detail_w = if detail.is_empty() {
        0.0
    } else {
        (m.width(detail, shrunk(caps, 0.8)) + pad * 0.5).min((area.w - pad).max(0.0))
    };
    (
        wrap_lines_first(m, text, right - left - detail_w, right - left, caps),
        detail_w,
    )
}

/// How wide a segment of the head is, as the font draws it (`m`): its key's frame and the gap
/// where it has one, its word and its padding; never wider than the row (`width`, inside its
/// ends).
pub fn head_segment_w(m: &dyn Measure, width: f32, caps: f32, segment: &HeadSegment) -> f32 {
    let width = clean(width);
    let key_part = if segment.key.is_empty() {
        0.0
    } else {
        (m.width(&segment.key, caps) + KEY_PAD * 2.0 * caps).max(HEAD_KEY * caps) + KEY_GAP * caps
    };
    (key_part + m.width(&segment.word, caps) + SEGMENT_PAD * 2.0 * caps).min(width)
}

/// Where the segment after `used` pixels of a line ends: [`HEAD_GAP`] after what is there,
/// then its width ([`head_segment_w`]).
fn head_ends(m: &dyn Measure, used: f32, width: f32, caps: f32, segment: &HeadSegment) -> f32 {
    used + if used > 0.0 { HEAD_GAP * caps } else { 0.0 } + head_segment_w(m, width, caps, segment)
}

/// On which line of the head each segment goes, and how many lines they take, in a row
/// `width` wide inside its ends: side by side in their order as many as fit, a gap between
/// two; over more than one line, spread evenly over them (two and two reads as a grid, three
/// and one as a leftover), a line breaking early where the next segment does not fit.
fn head_layout(
    m: &dyn Measure,
    width: f32,
    caps: f32,
    segments: &[HeadSegment],
) -> (usize, Vec<usize>) {
    let width = clean(width);
    let fits = |used: f32, segment: &HeadSegment| head_ends(m, used, width, caps, segment);
    let mut lines = 0;
    let mut used = width + 1.0;
    for segment in segments {
        if fits(used, segment) > width + 0.01 {
            lines += 1;
            used = 0.0;
        }
        used = fits(used, segment);
    }
    if lines <= 1 {
        return (lines, vec![0; segments.len()]);
    }
    let per_line = segments.len().div_ceil(lines);
    let mut places = Vec::with_capacity(segments.len());
    let mut line = 0;
    let mut used = 0.0;
    let mut on_line = 0;
    for segment in segments {
        if on_line > 0 && (on_line >= per_line || fits(used, segment) > width + 0.01) {
            line += 1;
            used = 0.0;
            on_line = 0;
        }
        places.push(line);
        used = fits(used, segment);
        on_line += 1;
    }
    (line + 1, places)
}

/// How many lines the head's segments take in a row `width` wide inside its ends
/// ([`head_layout`]); none for none.
pub fn head_lines(m: &dyn Measure, width: f32, caps: f32, segments: &[HeadSegment]) -> usize {
    head_layout(m, width, caps, segments).0
}

/// How many lines of [`HEAD_LINE`] capitals the head's rectangle holds, as whoever laid the
/// panel out sized it; one at least.
pub fn head_lines_in(area: &Area, caps: f32) -> usize {
    let unit = HEAD_LINE * caps;
    if !(area.h.is_finite() && unit.is_finite() && unit > 0.0) {
        return 1;
    }
    ((area.h / unit).round() as usize).max(1)
}

/// The head's buttons in its row, given [`HEAD_LINE`] capitals a line: side by side from
/// the row's left on its first line, each as wide as [`head_segment_w`] says and a
/// [`HEAD_GAP`] from the next, over as many lines as [`head_layout`] gives them; none past the
/// row's lines. A button's rectangle is where it is drawn and where it takes a click. Empty
/// for none.
pub fn head_segments(
    m: &dyn Measure,
    area: &Area,
    caps: f32,
    segments: &[HeadSegment],
) -> Vec<Area> {
    let lines = head_lines_in(area, caps);
    let left = area.x + ROW_END * caps;
    let width = inner_w(area.w, caps);
    let (_, places) = head_layout(m, width, caps, segments);
    let mut used = 0.0;
    let mut on = 0;
    segments
        .iter()
        .zip(places)
        .map(|(segment, line)| {
            let w = head_segment_w(m, width, caps, segment);
            if line != on {
                used = 0.0;
                on = line;
            }
            let strip = line_of(area, line.min(lines - 1) + 1, lines);
            let at = Area {
                x: left + used,
                y: strip.y,
                w,
                h: strip.h,
            };
            used += w + HEAD_GAP * caps;
            at
        })
        .collect()
}

/// The key frame inside the segment `area` of the head, for `key`: at its left, a square of
/// [`HEAD_KEY`] capitals at least, about the middle of its line. `None` where the key is empty.
pub fn head_key_box(m: &dyn Measure, area: &Area, caps: f32, key: &str) -> Option<Area> {
    if key.is_empty() {
        return None;
    }
    let w = (m.width(key, caps) + KEY_PAD * 2.0 * caps).max(HEAD_KEY * caps);
    let mid = area.centre()[1];
    Some(Area {
        x: area.x + SEGMENT_PAD * caps,
        y: mid - HEAD_KEY * caps * 0.5,
        w,
        h: HEAD_KEY * caps,
    })
}

/// A side's swatch in its row ([`Control::Side`]): a square of [`SWATCH`] capitals at the
/// row's left, about the middle of its first line.
pub fn swatch(area: &Area, caps: f32) -> Area {
    let side = SWATCH * caps;
    let mid1 = area.y + (area.h / lines_in(area, caps) as f32) * 0.5;
    Area {
        x: area.x + ROW_END * caps,
        y: mid1 - side * 0.5,
        w: side,
        h: side,
    }
}

/// A row's `×` in its row ([`Control::Cross`]), as the font draws its `label` (`m`): a
/// square of [`CROSS`] capitals at the right of the label's last line where it fits beside
/// the label, else of the line under the label, where a button's box is.
pub fn cross_box(m: &dyn Measure, area: &Area, caps: f32, label: &str) -> Area {
    let lines = lines_in(area, caps);
    let inner = inner_w(area.w, caps);
    let stack = Stack::of(m, inner, caps, label, "");
    let on = if last_leaves(m, inner, caps, &stack, CROSS * caps + BOX_PAD * caps) {
        stack.label_lines()
    } else {
        stack.label_lines() + 1
    };
    let line = line_of(area, on.min(lines), lines);
    let side = line.h.min(CROSS * caps);
    Area {
        x: area.x + area.w - ROW_END * caps - side,
        y: line.y + (line.h - side) * 0.5,
        w: side,
        h: side,
    }
}

/// The head of the left panel ([`PanelRowKind::Head`]): a frame round the segments of each
/// line they take and a divider between two of one line, the panel that is open lit and the
/// segment under the pointer with a breath; each with its key in a frame where the host binds
/// one, and its word.
#[allow(clippy::too_many_arguments)]
fn draw_head(
    painter: &egui::Painter,
    row: &PanelRow,
    caps: f32,
    segments: &[HeadSegment],
    lit: Option<usize>,
    at: Option<[f32; 2]>,
    theme: &Theme,
    text: egui::Color32,
    dim: egui::Color32,
) {
    let area = row.area;
    if !(area.w.is_finite() && area.h.is_finite() && area.w > 0.0 && area.h > 0.0) {
        return;
    }
    let round = caps * 0.25;
    let role = |which: Role, alpha: f64| color32(theme.palette.colors().role(which, alpha), 1.0);
    let m: &dyn Measure = painter;
    let places = head_segments(m, &area, caps, segments);
    for (i, (segment, place)) in segments.iter().zip(&places).enumerate() {
        let on = lit == Some(i);
        let over = at.is_some_and(|p| place.contains(p));
        let ink = if on { role(Role::Objective, 1.0) } else { text };
        // Each button is a button of its own: its frame, filled when it is the panel's or
        // under the pointer.
        if on {
            painter.rect_filled(place.rect(), round, role(Role::Objective, 0.30));
        } else if over {
            painter.rect_filled(place.rect(), round, text.linear_multiply(0.10));
        }
        painter.rect_stroke(
            place.rect(),
            round,
            egui::Stroke::new(FRAME, if on { ink } else { dim }),
            egui::StrokeKind::Inside,
        );
        let mid = place.centre()[1];
        let word_x = if let Some(key_box) = head_key_box(m, place, caps, &segment.key) {
            painter.rect_stroke(
                key_box.rect(),
                0.0,
                egui::Stroke::new(KEY_STROKE, ink),
                egui::StrokeKind::Inside,
            );
            let g = crate::inventory::galley_capped(painter, &segment.key, caps, ink, usize::MAX);
            let size = g.size();
            painter.galley(
                egui::Pos2::new(key_box.centre()[0] - size.x * 0.5, mid - size.y * 0.5),
                g,
                ink,
            );
            key_box.x + key_box.w + KEY_GAP * caps
        } else {
            place.x + SEGMENT_PAD * caps
        };
        text_at(
            painter,
            &segment.word,
            (word_x, mid),
            caps,
            ink,
            (place.x + place.w - SEGMENT_PAD * caps - word_x).max(0.0),
        );
    }
}

/// A line whose words wrap ([`PanelRowKind::Wrapped`]): each of its lines whole where it fits,
/// its detail (a key cap) at the right of its first, cut where it is too wide.
fn draw_wrapped(
    painter: &egui::Painter,
    row: &PanelRow,
    caps: f32,
    text: egui::Color32,
    dim: egui::Color32,
) {
    let area = row.area;
    if !(area.w.is_finite() && area.h.is_finite() && area.w > 0.0 && area.h > 0.0) {
        return;
    }
    let pad = caps * 0.7;
    let (lines, detail_w) = wrapped_lines(painter, &area, caps, &row.text, &row.detail);
    let line_h = area.h / lines.len().max(1) as f32;
    if !row.detail.is_empty() {
        text_right_cut(
            painter,
            &row.detail,
            (area.x + area.w - pad * 0.6, area.y + line_h * 0.5),
            shrunk(caps, 0.8),
            dim,
            detail_w,
        );
    }
    let left = area.x + pad * 0.6;
    for (k, line) in lines.iter().enumerate() {
        // The first line leaves the key cap its room; the lines under it run the whole width.
        let beside = if k == 0 { detail_w } else { 0.0 };
        text_at(
            painter,
            line,
            (left, area.y + line_h * (k as f32 + 0.5)),
            caps,
            text,
            area.w - pad * 1.2 - beside,
        );
    }
}

/// The foot line of a panel ([`PanelRowKind::Foot`]): a hairline parts it from the rows, and
/// its sentence is wrapped over the row's lines of [`WRAP_LINE`] capitals, the last cut with
/// an ellipsis; a refusal is in the `warning` role.
fn draw_foot(
    painter: &egui::Painter,
    row: &PanelRow,
    caps: f32,
    warning: bool,
    theme: &Theme,
    dim: egui::Color32,
) {
    let area = row.area;
    if !(area.w.is_finite() && area.h.is_finite() && area.w > 0.0 && area.h > 0.0) {
        return;
    }
    let left = area.x + ROW_END * caps;
    let width = area.w - ROW_END * caps * 2.0;
    let lines = wrap_lines(painter, &row.text, width, caps, wrapped_in(&area, caps));
    if lines.is_empty() {
        return;
    }
    let line_h = area.h / lines.len() as f32;
    let ink = if warning {
        color32(theme.palette.colors().role(Role::Warning, 1.0), 1.0)
    } else {
        dim
    };
    painter.line_segment(
        [
            egui::Pos2::new(area.x, area.y - caps * 0.04),
            egui::Pos2::new(area.x + area.w, area.y - caps * 0.04),
        ],
        egui::Stroke::new(FRAME, dim.linear_multiply(0.5)),
    );
    for (k, line) in lines.iter().enumerate() {
        text_at(
            painter,
            line,
            (left, area.y + line_h * (k as f32 + 0.5)),
            caps,
            ink,
            width,
        );
    }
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
        // A panel whose first row is the head of its panels draws no title: the head is it.
        let head = panel
            .rows
            .first()
            .is_some_and(|row| matches!(row.kind, PanelRowKind::Head { .. }));
        if !strip && !head {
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
                    draw_line(painter, row, dim, dim, shrunk(caps, 0.8));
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
                    draw_field_text(painter, row, text, dim, caps);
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
                    // Its name under it, centred on its lines inside the picture's inset:
                    // a line is [`TILE_NAME`] capitals, as many as the host made room for
                    // under the tile ([`tile_name_lines`]), and it never runs to the tile's
                    // edge.
                    let room = (row.area.w - caps * TILE_INSET * 2.0).max(0.0);
                    let name_caps = shrunk(caps, 0.9);
                    let most = ((row.area.h - side) / (caps * TILE_NAME) + 0.01)
                        .floor()
                        .max(1.0) as usize;
                    let ink = if *chosen {
                        role(Role::Objective, 1.0)
                    } else {
                        text
                    };
                    for (k, line) in wrap_lines(painter, &row.text, room, name_caps, most)
                        .iter()
                        .enumerate()
                    {
                        let name_w = painter.width(line, name_caps).min(room);
                        text_at(
                            painter,
                            line,
                            (
                                row.area.x + caps * TILE_INSET + (room - name_w) * 0.5,
                                row.area.y + side + caps * TILE_NAME * (k as f32 + 0.5),
                            ),
                            name_caps,
                            ink,
                            room,
                        );
                    }
                    // How many stand in the world, in the picture's corner.
                    text_right_cut(
                        painter,
                        &row.detail,
                        (inset.right() - caps * 0.1, inset.top() + caps * 0.6),
                        shrunk(caps, 0.75),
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
                PanelRowKind::Head {
                    segments,
                    lit,
                    caps: head_caps,
                } => {
                    draw_head(
                        painter,
                        row,
                        *head_caps,
                        segments,
                        *lit,
                        frame.pointer,
                        theme,
                        text,
                        dim,
                    );
                }
                PanelRowKind::Wrapped => draw_wrapped(painter, row, caps, text, dim),
                PanelRowKind::Foot { warning } => {
                    draw_foot(painter, row, caps, *warning, theme, dim)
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
/// A row of a label and its value: the label from the left over as many lines as its
/// words take, and the value at the right of its last line where it fits, else its lines
/// under the label ([`Stack::of`]). Nothing is cut: the host makes the row as many lines as
/// [`line_lines`] says.
fn draw_line(
    painter: &egui::Painter,
    row: &PanelRow,
    ink: egui::Color32,
    dim: egui::Color32,
    size: f32,
) {
    let caps = size;
    let area = row.area;
    if !(area.w.is_finite() && area.h.is_finite() && area.w > 0.0 && area.h > 0.0) {
        return;
    }
    let pad = caps * 0.7;
    let left = area.x + pad * 0.6;
    let right = area.x + area.w - pad * 0.6;
    let room = right - left;
    let m: &dyn Measure = painter;
    let stack = Stack::of(m, room, caps, &row.text, &row.detail);
    let lines = stack.lines().max(1) as f32;
    // A row taller than its lines keeps the extra above and below, as a one-line row does.
    let line_h = area.h / lines;
    let top = area.y + line_h * 0.5;
    let detail_caps = shrunk(caps, 0.8);
    for (k, text) in stack.label.iter().enumerate() {
        text_at(
            painter,
            text,
            (left, top + line_h * k as f32),
            caps,
            ink,
            room + 0.5,
        );
    }
    if stack.beside {
        if !row.detail.is_empty() {
            let on = top + line_h * (stack.label_lines() - 1) as f32;
            let w = (room - stack.last_w(m, caps) - GAP * caps).max(0.0);
            text_right_cut(painter, &row.detail, (right, on), detail_caps, dim, w);
        }
    } else {
        for (k, text) in stack.value.iter().enumerate() {
            let on = top + line_h * (stack.label_lines() + k) as f32;
            text_right_cut(painter, text, (right, on), detail_caps, dim, room);
        }
    }
}

/// The text of a field (what is typed into it): its label from the left, what is typed at
/// the right, each cut where the row ends. A field is one line: its text is the player's
/// own, and the caret walks through it.
fn draw_field_text(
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
    let m: &dyn Measure = painter;
    let detail_w = if row.detail.is_empty() {
        0.0
    } else {
        text_right_cut(
            painter,
            &row.detail,
            (right, mid),
            caps,
            dim,
            (row.area.w * 0.7).min(m.width(&row.detail, caps) + 0.5),
        )
    };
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
    use crate::menu::EguiMeasure;

    /// The renderer's fonts, as a measure without a painter.
    fn measure() -> EguiMeasure {
        EguiMeasure::default()
    }

    #[test]
    fn a_chip_is_its_key_and_its_verb_and_nothing_is_drawn_under_nine_pixels() {
        let m = measure();
        assert_eq!(m.width("", 10.0), 0.0);
        assert!(m.width("move", 10.0) < m.width("patrol", 10.0));
        // A text's share of its row's capitals is raised to nine pixels on a short frame: a
        // relation's chips (0.8) at 640 x 360 are the row's own size.
        assert!((shrunk(11.88, 0.8) - 9.504).abs() < 1e-4);
        assert_eq!(shrunk(9.0, 0.8), MIN_CAPS_PX);
        assert_eq!(shrunk(9.0, RELATION_CAPS), MIN_CAPS_PX);
        assert_eq!(shrunk(9.0, 0.75), MIN_CAPS_PX);
        assert!((shrunk(20.0, 0.5) - 10.0).abs() < 1e-4);
        // A key frame is at least a square of the frame's height; a chip adds the gap and
        // the verb; without a key there is no frame and no gap.
        assert_eq!(key_w(&m, "H", 10.0), 19.0);
        assert!(key_w(&m, "Ctrl+D", 10.0) > 19.0);
        // A chip is its key, the gap, its verb, the insets of its note and of its right edge,
        // as the font draws them.
        assert_eq!(
            chip_w(&m, "", "keys", "", 10.0),
            m.width("keys", 10.0) + 7.0 * CHIP_RIGHT_INSET
        );
        assert_eq!(
            chip_w(&m, "H", "hold", "", 10.0),
            key_w(&m, "H", 10.0) + KEY_GAP * 10.0 + m.width("hold", 10.0) + 7.0 * CHIP_RIGHT_INSET
        );
        assert!(
            chip_w(&m, "Z", "take back", "· 2 removed", 10.0)
                > chip_w(&m, "Z", "take back", "", 10.0) + m.width("· 2 removed", 8.0)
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
        let m = measure();
        // A row of the inspector at 960 x 540: the panel is 202 pixels wide inside its
        // padding and its capitals are 11.9 pixels.
        let (wide, narrow, caps) = (202.5, 80.0, 11.9);
        let ends = ROW_END * caps * 2.0;
        let segmented = Control::Segmented {
            segments: vec!["hold".into(), "guard".into()],
            lit: Some(0),
        };
        // A readout is one line; a slider is too when its label, its track and its value fit
        // on the line.
        assert_eq!(
            control_lines(&m, wide, caps, "Health", "95 of 100", &Control::Readout),
            1
        );
        assert_eq!(
            control_lines(&m, wide, caps, "Rain", "0 %", &slider(0.5)),
            1
        );
        // What a slider needs on one line: its label, the track ([`MIN_BESIDE`] at least),
        // the value and the gaps. A hair less, and the value stands beside the label with
        // the track under them (two lines); too little for the value beside the label, and
        // it goes under the label with the track under it (three).
        let one_line = |label: &str, value: &str| {
            m.width(label, caps)
                + GAP * caps
                + MIN_BESIDE * caps
                + GAP * caps
                + m.width(value, caps)
                + GAP * caps
                + ends
        };
        assert_eq!(
            control_lines(
                &m,
                one_line("Health", "95 of 100") + 0.5,
                caps,
                "Health",
                "95 of 100",
                &slider(0.5)
            ),
            1
        );
        assert_eq!(
            control_lines(
                &m,
                one_line("Health", "95 of 100") - 1.0,
                caps,
                "Health",
                "95 of 100",
                &slider(0.5)
            ),
            2
        );
        let both = m.width("Health", caps) + GAP * caps + m.width("95 of 100", caps) + ends;
        assert_eq!(
            control_lines(&m, both + 0.5, caps, "Health", "95 of 100", &slider(0.5)),
            2
        );
        assert_eq!(
            control_lines(&m, both - 1.0, caps, "Health", "95 of 100", &slider(0.5)),
            3
        );
        // In a narrow panel the value goes under the label and the track under it.
        assert_eq!(
            control_lines(&m, narrow, caps, "Health", "95 of 100", &slider(0.5)),
            3
        );
        // A segmented control is two lines: the label with its caption, then its segments; one
        // more for each line the words do not fit on; a dial three.
        assert_eq!(control_lines(&m, wide, caps, "Order", "", &segmented), 2);
        let formation_words: Vec<String> = ["none", "line", "wedge", "column"]
            .map(String::from)
            .to_vec();
        let formations = Control::Segmented {
            segments: formation_words.clone(),
            lit: None,
        };
        let chip_lines = segment_lines(&m, wide - ends, caps, &formation_words);
        assert_eq!(
            control_lines(&m, wide, caps, "Formation", "mixed", &formations),
            1 + chip_lines
        );
        // In a narrow row the value goes under the label first (two lines), then the chips.
        let thin = Stack::of(&m, 90.0 - ends, caps, "Formation", "mixed");
        assert_eq!(thin.lines(), 2, "{thin:?}");
        assert_eq!(
            control_lines(&m, 90.0, caps, "Formation", "mixed", &formations),
            thin.lines() + segment_lines(&m, 90.0 - ends, caps, &formation_words)
        );
        assert_eq!(
            segment_lines(&m, wide - ends, caps, &["no side".into(), "blue".into()]),
            1
        );
        assert_eq!(control_lines(&m, wide, caps, "Wind", "3 m/s", &dial()), 3);
        // A button beside its label, or under it where the two do not fit; a field from its
        // label to the row's end, or under a label that leaves no room.
        assert_eq!(
            control_lines(&m, wide, caps, "Timer `bell`", "start", &Control::Button),
            1
        );
        let button_row = m.width("Timer `bell`", caps)
            + GAP * caps
            + m.width("start", caps)
            + BOX_PAD * 2.0 * caps
            + ends;
        assert_eq!(
            control_lines(
                &m,
                button_row + 0.5,
                caps,
                "Timer `bell`",
                "start",
                &Control::Button
            ),
            1
        );
        assert_eq!(
            control_lines(
                &m,
                button_row - 1.0,
                caps,
                "Timer `bell`",
                "start",
                &Control::Button
            ),
            2
        );
        assert_eq!(
            control_lines(
                &m,
                wide,
                caps,
                "Name",
                "Scout",
                &Control::Field { caret: None }
            ),
            1
        );
        assert_eq!(
            control_lines(
                &m,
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

    /// What [`paint`] drew of a panel, with the engine's fonts and no GPU: its shapes.
    fn painted_shapes(frame: &PanelFrame) -> Vec<egui::Shape> {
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
            .into_iter()
            .map(|clipped| clipped.shape)
            .collect()
    }

    /// What [`paint`] drew of a panel's words: the texts of its galleys.
    fn painted(frame: &PanelFrame) -> Vec<String> {
        painted_shapes(frame)
            .iter()
            .filter_map(|s| match s {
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
    fn the_inspector_s_rows_are_drawn_whole_in_english_and_in_flemish_dutch() {
        let m = measure();
        // The words of the inspector and of the world panel, in English and in nl-BE: the
        // measure is the font's own layout, so what is laid out is what is drawn.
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
            "Alpha 1 · entity 4",
            "Alpha 1 · entiteit 4",
            "100 van 100",
            "2 op de been · 0 neergehaald",
        ];
        for caps in [9.0, 11.88, 23.76] {
            for word in words {
                let drawn = drawn_w(word, caps);
                assert_eq!(drawn, m.width(word, caps), "{word:?} at {caps}");
            }
        }
        // The inspector of one character, in English and in Flemish Dutch, as the mode lays
        // it out: at 960 x 540 (202 wide, capitals 11.88), at 640 x 360 (132.5 wide,
        // capitals 9) and with a text twice as tall at 960 x 540. Nothing is cut: every
        // label and every value is drawn, whole or over its lines, and every segment's word.
        let english = || -> Vec<(&'static str, &'static str, Control)> {
            let seg = |words: &[&str], lit: Option<usize>| Control::Segmented {
                segments: words.iter().map(|w| (*w).to_string()).collect(),
                lit,
            };
            vec![
                ("Entity", "Alpha 1 · entity 4", Control::Readout),
                ("Name", "Alpha 1", Control::Field { caret: None }),
                ("Health", "100 of 100", slider(1.0)),
                ("Side", "blue", seg(&["no side", "blue", "red"], Some(1))),
                ("Order", "hold", seg(&["hold", "guard"], Some(0))),
                (
                    "Alertness",
                    "safe",
                    seg(&["safe", "aware", "combat"], Some(0)),
                ),
                (
                    "Stance",
                    "standing",
                    seg(&["standing", "crouched", "prone"], Some(0)),
                ),
                ("Group", "none", Control::Field { caret: None }),
                (
                    "Formation",
                    "none",
                    seg(&["none", "line", "wedge", "column"], None),
                ),
            ]
        };
        let dutch = || -> Vec<(&'static str, &'static str, Control)> {
            let seg = |words: &[&str], lit: Option<usize>| Control::Segmented {
                segments: words.iter().map(|w| (*w).to_string()).collect(),
                lit,
            };
            vec![
                ("Entiteit", "Alpha 1 · entiteit 4", Control::Readout),
                ("Naam", "Alpha 1", Control::Field { caret: None }),
                ("Gezondheid", "100 van 100", slider(1.0)),
                ("Kant", "blue", seg(&["geen kant", "blue", "red"], Some(1))),
                ("Order", "houden", seg(&["houden", "bewaken"], Some(0))),
                (
                    "Alertheid",
                    "veilig",
                    seg(&["veilig", "alert", "gevecht"], Some(0)),
                ),
                (
                    "Houding",
                    "staand",
                    seg(&["staand", "hurkend", "liggend"], Some(0)),
                ),
                ("Groep", "geen", Control::Field { caret: None }),
                (
                    "Formatie",
                    "geen",
                    seg(&["geen", "lijn", "wig", "kolom"], None),
                ),
            ]
        };
        for (caps, w) in [(11.88, 202.344), (9.0, 132.5), (23.76, 202.344)] {
            for rows in [english(), dutch()] {
                let inner = w - ROW_END * caps * 2.0;
                let mut at = 0.0;
                let laid: Vec<PanelRow> = rows
                    .iter()
                    .map(|(label, detail, control)| {
                        let lines = control_lines(&m, w, caps, label, detail, control);
                        assert!(lines >= 1, "{label:?} at {caps}: {lines} lines");
                        let row = PanelRow {
                            id: format!("row:{label}"),
                            area: Area {
                                x: 19.836,
                                y: at,
                                w,
                                h: CONTROL_LINE * caps * lines as f32,
                            },
                            text: (*label).to_string(),
                            detail: (*detail).to_string(),
                            kind: PanelRowKind::Control {
                                focused: false,
                                control: control.clone(),
                            },
                        };
                        at += CONTROL_LINE * caps * lines as f32 + caps * 0.08;
                        row
                    })
                    .collect();
                let frame = PanelFrame {
                    panels: vec![Panel {
                        area: Area {
                            x: 11.52,
                            y: 0.0,
                            w: w + 16.6,
                            h: at + caps,
                        },
                        title: "Inspector".into(),
                        caps,
                        rows: laid,
                    }],
                    pointer: None,
                };
                let texts = words_of(&frame);
                assert!(
                    texts.iter().all(|t| !t.contains('\u{2026}')),
                    "caps {caps}: something is cut: {texts:?}"
                );
                // Every label and every value is drawn, whole or over its lines; every
                // segment's word too.
                for (label, detail, control) in &rows {
                    for line in wrap_lines(&m, label, inner, caps, usize::MAX) {
                        assert!(texts.contains(&line), "caps {caps}: {line:?}: {texts:?}");
                    }
                    if !detail.is_empty() {
                        for line in wrap_lines(&m, detail, inner, caps, usize::MAX) {
                            assert!(texts.contains(&line), "caps {caps}: {line:?}: {texts:?}");
                        }
                    }
                    if let Control::Segmented { segments, .. } = control {
                        for word in segments {
                            assert!(texts.contains(word), "caps {caps}: {word:?}: {texts:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_parts_of_a_control_lie_in_its_row_and_follow_its_lines() {
        let m = measure();
        let caps = 11.9;
        let row = Area {
            x: 10.0,
            y: 100.0,
            w: 202.5,
            h: CONTROL_LINE * caps,
        };
        let ends = ROW_END * caps * 2.0;
        // A slider beside its label: the track lies right of the label and left of the value,
        // inside the row, and is as wide as it needs to be.
        let t = track(&m, &row, caps, "Rain", "0 %");
        assert!(
            t.x > row.x + ROW_END * caps + m.width("Rain", caps)
                && t.x + t.w < row.x + row.w - ROW_END * caps - m.width("0 %", caps),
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
        // Where the label and the value fit a line but the track does not, the track is on the
        // second line, across the row.
        let both = m.width("Health", caps) + GAP * caps + m.width("95 of 100", caps) + ends + 0.5;
        let two = Area {
            w: both,
            h: CONTROL_LINE * caps * 2.0,
            ..row
        };
        assert_eq!(
            control_lines(&m, two.w, caps, "Health", "95 of 100", &slider(0.5)),
            2
        );
        let t2 = track(&m, &two, caps, "Health", "95 of 100");
        assert!(t2.y >= row.y + CONTROL_LINE * caps && t2.w >= t.w, "{t2:?}");
        // A long label and its value, the one under the other, and the track under them: as
        // many lines as the words take and one more, the track on the last, across the row.
        let (label, value) = ("Health and the weather of the hour", "95 of 100");
        let inner = 80.0 - ends;
        let label_lines = wrap_lines(&m, label, inner, caps, usize::MAX).len();
        let value_lines = wrap_lines(&m, value, inner, caps, usize::MAX).len();
        assert!(
            label_lines >= 2 && value_lines >= 1,
            "{label_lines} {value_lines}"
        );
        let lines = control_lines(&m, 80.0, caps, label, value, &slider(0.5));
        assert_eq!(lines, label_lines + value_lines + 1);
        let tall = Area {
            w: 80.0,
            h: CONTROL_LINE * caps * lines as f32,
            ..row
        };
        let t4 = track(&m, &tall, caps, label, value);
        assert!(
            t4.y >= tall.y + CONTROL_LINE * caps * (lines - 1) as f32 - 0.01
                && t4.w >= 80.0 - ends - 0.01,
            "{t4:?}"
        );
        // The segments lie side by side from the row's left, each as wide as its word and its
        // padding, wrapping when the next word does not fit; the last inside the row.
        let words = ["none", "line", "wedge", "column"].map(String::from);
        let seg = Area {
            w: 120.0,
            h: CONTROL_LINE * caps * 3.0,
            ..row
        };
        let left = seg.x + ROW_END * caps;
        let right = seg.x + seg.w - ROW_END * caps;
        let areas = segments(&m, &seg, caps, "Formation", "", &words);
        assert_eq!(areas.len(), 4);
        assert!(
            (areas[0].x - left).abs() < 0.01
                && (areas[0].y - (seg.y + CONTROL_LINE * caps)).abs() < 0.01,
            "{:?}",
            areas[0]
        );
        let mut lines = 1;
        for pair in areas.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if (a.y - b.y).abs() < 0.01 {
                assert!((b.x - a.x - a.w).abs() < 0.01, "side by side: {a:?} {b:?}");
            } else {
                lines += 1;
                assert!(
                    b.y > a.y && (b.x - left).abs() < 0.01,
                    "a new line: {a:?} {b:?}"
                );
            }
        }
        assert_eq!(lines, segment_lines(&m, seg.w - ends, caps, &words));
        assert!(lines >= 2, "the words wrap in a narrow row: {areas:?}");
        for a in &areas {
            assert!(
                a.x + a.w <= right + 0.01 && a.y + a.h <= seg.y + seg.h + 0.01,
                "{a:?}"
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
        let shared = segments(&m, &short, caps, "Order", "", &two);
        assert!(
            shared[1].x + shared[1].w <= short.x + short.w - ROW_END * caps + 0.01,
            "{shared:?}"
        );
        assert!(
            (shared[0].w - shared[1].w).abs() < 0.01 && shared[1].y > shared[0].y,
            "{shared:?}"
        );
        // A button at the right of its line, a field from its label to the row's end.
        let b = button_box(&m, &row, caps, "Timer", "start");
        assert!(
            (b.x + b.w - (row.x + row.w - ROW_END * caps)).abs() < 0.01
                && b.y >= row.y
                && b.y + b.h <= row.y + row.h
                && b.w >= m.width("start", caps),
            "{b:?}"
        );
        let f = field_box(&m, &row, caps, "Name");
        assert!(
            f.x > row.x + ROW_END * caps + m.width("Name", caps)
                && f.x + f.w <= row.x + row.w
                && f.x < b.x,
            "{f:?}"
        );
        // A dial: a square at the right of its row, the slider's track beside it, under the
        // label's line.
        let tall = Area {
            h: CONTROL_LINE * caps * 3.0,
            ..row
        };
        let (t3, d) = dial_parts(&m, &tall, caps, "Wind", "3 m/s");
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
        // (The name is never drawn under nine pixels: 0.9 of 9.7 would be 8.7.)
        assert!(
            long.0.chars().count() >= 7,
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

    /// A row of a kind, unplaced, as the tests place it.
    fn kind_row(id: &str, text: &str, detail: &str, kind: PanelRowKind) -> PanelRow {
        PanelRow {
            id: id.into(),
            area: Area::default(),
            text: text.into(),
            detail: detail.into(),
            kind,
        }
    }

    /// A panel with one row, as the inspector is placed at 960 x 540.
    fn one_row(caps: f32, row: PanelRow) -> PanelFrame {
        PanelFrame {
            panels: vec![Panel {
                area: Area {
                    x: 11.5,
                    y: 30.0,
                    w: 219.0,
                    h: 420.0,
                },
                title: "Inspector".into(),
                caps,
                rows: vec![row],
            }],
            pointer: None,
        }
    }

    /// The texts the panel drew that are not its title.
    fn words_of(frame: &PanelFrame) -> Vec<String> {
        painted(frame)
            .into_iter()
            .filter(|t| t != "Inspector")
            .collect()
    }

    #[test]
    fn the_head_is_one_line_of_segments_and_wraps_at_two_hundred_without_losing_a_word() {
        let segments = |keys: [&str; 4]| {
            ["inspector", "world", "sides", "keys"]
                .iter()
                .zip(keys)
                .map(|(word, key)| HeadSegment {
                    key: key.into(),
                    word: (*word).into(),
                })
                .collect::<Vec<_>>()
        };
        // The left panel at 960 x 540: 219 pixels wide, its rows 202.5 inside its padding;
        // the head in the strip's capitals, its words a little smaller than the rows'.
        let (caps, width) = (11.88f32, 202.5f32);
        let head_caps = 9.72;
        let m = measure();
        let free = segments(["", "", "", ""]);
        let bound = segments(["I", "F2", "F3", "F1"]);
        // At the text's own size the four panels unbound take one line; with every key bound
        // two lines, two and two (a grid, not three and a leftover); every word and every key
        // is drawn whole.
        assert_eq!(head_lines(&m, width, head_caps, &free), 1);
        let lines = head_lines(&m, width, head_caps, &bound);
        assert_eq!(lines, 2, "bound: {lines} lines");
        let row = Area {
            x: 11.5,
            y: 30.0,
            w: 219.0,
            h: HEAD_LINE * head_caps * lines as f32,
        };
        let frame = |row: Area, segments: Vec<HeadSegment>| {
            one_row(
                caps,
                PanelRow {
                    id: "head".into(),
                    area: row,
                    ..kind_row(
                        "head",
                        "",
                        "",
                        PanelRowKind::Head {
                            segments,
                            lit: Some(0),
                            caps: head_caps,
                        },
                    )
                },
            )
        };
        let drawn = painted(&frame(row, bound.clone()));
        for word in ["inspector", "world", "sides", "keys", "I", "F2", "F3", "F1"] {
            assert!(
                drawn.iter().any(|t| t == word),
                "{word:?} is drawn; drawn: {drawn:?}"
            );
        }
        // A panel whose first row is the head draws no title over it: the head is its title.
        assert!(drawn.iter().all(|t| t != "Inspector"), "{drawn:?}");
        // A segment takes a click (it opens or closes its panel).
        let free_row = Area {
            h: HEAD_LINE * head_caps,
            ..row
        };
        assert!(
            frame(free_row, free.clone())
                .row("head")
                .is_some_and(PanelRow::takes_click)
        );
        // On one line the four stand side by side, inside the row.
        let places = head_segments(&m, &free_row, head_caps, &free);
        assert_eq!(places.len(), 4);
        assert!((places[0].y - places[3].y).abs() < 0.01 && places[3].x > places[0].x);
        for place in &places {
            assert!(
                place.x >= free_row.x
                    && place.x + place.w <= free_row.x + free_row.w + 0.01
                    && place.y >= free_row.y
                    && place.y + place.h <= free_row.y + free_row.h + 0.01,
                "{place:?}"
            );
        }
        // Two and two: the first line holds the first two side by side, the second the other
        // two, each inside the row.
        let places = head_segments(&m, &row, head_caps, &bound);
        assert_eq!(places.len(), 4);
        assert!((places[0].y - places[1].y).abs() < 0.01 && places[1].x > places[0].x);
        assert!((places[2].y - places[3].y).abs() < 0.01 && places[3].x > places[2].x);
        assert!(places[2].y > places[0].y);
        for place in &places {
            assert!(
                place.x >= row.x
                    && place.x + place.w <= row.x + row.w + 0.01
                    && place.y >= row.y
                    && place.y + place.h <= row.y + row.h + 0.01,
                "{place:?}"
            );
        }
        // At 200 % the segments take a line each, or two short ones share one, all inside the
        // row; unbound, every word is still whole.
        let big = head_caps * 2.0;
        let lines = head_lines(&m, width, big, &free);
        assert!((2..=4).contains(&lines), "{lines}");
        let tall = Area {
            h: HEAD_LINE * big * lines as f32,
            ..row
        };
        let places = head_segments(&m, &tall, big, &free);
        assert_eq!(places.len(), 4);
        for place in &places {
            assert!(
                place.x >= tall.x
                    && place.x + place.w <= tall.x + tall.w + 0.01
                    && place.y >= tall.y
                    && place.y + place.h <= tall.y + tall.h + 0.01,
                "{place:?}"
            );
        }
        let drawn = painted(&frame(tall, free));
        for word in ["inspector", "world", "sides", "keys"] {
            assert!(
                drawn.iter().any(|t| t == word),
                "{word:?} at 200 %; drawn: {drawn:?}"
            );
        }
        // A bound key's frame lies inside its segment; an unbound segment has none.
        let places = head_segments(&m, &tall, big, &bound);
        let key = head_key_box(&m, places.first().unwrap(), big, "I").expect("a key frame");
        let first = places.first().unwrap();
        assert!(
            key.x >= first.x && key.x + key.w <= first.x + first.w,
            "{key:?}"
        );
        assert!(head_key_box(&m, places.first().unwrap(), big, "").is_none());
    }

    #[test]
    fn the_head_s_buttons_are_as_tall_as_the_band_s_chips_and_stand_apart() {
        let segments = |keys: [&str; 4]| {
            ["inspector", "world", "sides", "keys"]
                .iter()
                .zip(keys)
                .map(|(word, key)| HeadSegment {
                    key: key.into(),
                    word: (*word).into(),
                })
                .collect::<Vec<_>>()
        };
        // The left panel at 960 x 540: 219 pixels wide, its rows 202.5 inside its padding;
        // the head in the strip's capitals, the band's too (batch19, 2026-12-19).
        let (width, head_caps) = (202.5f32, 9.72f32);
        let m = measure();
        for (scale, keys) in [
            (1.0, ["", "", "", ""]),
            (1.0, ["I", "F2", "F3", "F1"]),
            (2.0, ["", "", "", ""]),
            (2.0, ["I", "F2", "F3", "F1"]),
        ] {
            let caps = head_caps * scale;
            let head = segments(keys);
            let lines = head_lines(&m, width, caps, &head);
            let row = Area {
                x: 11.5,
                y: 30.0,
                w: 219.0,
                h: HEAD_LINE * caps * lines as f32,
            };
            let places = head_segments(&m, &row, caps, &head);
            assert_eq!(places.len(), 4, "{keys:?} at {scale}");
            // Every button is as tall as a chip's key frame in the band, in its capitals.
            let chip = key_w(&m, "I", caps);
            for place in &places {
                assert!(
                    place.h >= chip,
                    "{place:?} at {scale} is shorter than a chip's {chip}"
                );
            }
            // Two on one line stand apart, and one under another does not touch it: each
            // button is a button of its own, inside the head.
            for pair in places.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if (a.y - b.y).abs() < 0.01 {
                    assert!(a.x + a.w < b.x, "{a:?} touches {b:?} at {scale}");
                } else {
                    assert!(a.y + a.h <= b.y + 0.01, "{a:?} touches {b:?} at {scale}");
                }
            }
            for place in &places {
                assert!(
                    place.x >= row.x
                        && place.x + place.w <= row.x + row.w + 0.01
                        && place.y >= row.y
                        && place.y + place.h <= row.y + row.h + 0.01,
                    "{place:?} at {scale}"
                );
            }
        }
    }

    #[test]
    fn a_wrapped_row_keeps_every_word_at_the_text_s_size_and_at_two_hundred() {
        let m = measure();
        let caps = 10.0;
        // How the lines break: word by word before the one that does not fit; a word wider
        // than the width alone on its line; at most `most`, the rest kept on the last; a `·`
        // stays on the line of the word before it.
        assert!(wrap_lines(&m, "", 100.0, caps, 8).is_empty());
        let lines = |lines: &[&str]| lines.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let text = "one two three four five six";
        let w = m.width("one two three", caps) + 0.5;
        assert_eq!(
            wrap_lines(&m, text, w, caps, 8),
            lines(&["one two three", "four five six"])
        );
        assert_eq!(wrap_lines(&m, text, w, caps, 1), lines(&[text]));
        let wide_word = m.width("abcdefghij", caps);
        assert_eq!(
            wrap_lines(&m, "abcdefghij k", wide_word - 1.0, caps, 8),
            lines(&["abcdefghij", "k"])
        );
        assert_eq!(
            wrap_lines(
                &m,
                "Alpha 1 · entity 4",
                m.width("Alpha 1 ·", caps) + 0.5,
                caps,
                8
            ),
            lines(&["Alpha 1 ·", "entity 4"])
        );
        // A first line narrower than the rest (it leaves a key cap its room): its words are
        // taken while they fit in it, the others wrap over the full width.
        let full = m.width("three four five", caps) + 0.5;
        assert_eq!(
            wrap_lines_first(&m, text, m.width("one two", caps) + 0.5, full, caps),
            lines(&["one two", "three four five", "six"])
        );
        assert_eq!(
            wrap_lines_first(&m, "one two three", 100.0, 100.0, caps),
            wrap_lines(&m, "one two three", 100.0, caps, 8)
        );
        assert!(wrap_lines_first(&m, "", 60.0, 100.0, caps).is_empty());
        // A first word too wide for the narrow first line and whole on a full one: the first
        // line stays empty and the words run over the full width (none is cut).
        assert_eq!(
            wrap_lines_first(
                &m,
                "abcdefghij k",
                wide_word - 1.0,
                m.width("abcdefghij k", caps) + 0.5,
                caps
            ),
            lines(&["", "abcdefghij k"])
        );
        // The keys panel's rows, in English and in nl-BE, at the text's own size (capitals
        // 9.72 pixels at 540) and at 200 %: every line fits and none is cut; the key cap at
        // the right of the first line is whole.
        let labels = [
            "Game master: hold where they stand",
            "Game master: the list of prefabs to place",
            "Spelleider: de lijst te plaatsen prefabs",
            "Game master: fly the camera freely",
            "Game master: take the last edit back",
        ];
        for caps in [9.72, 19.44] {
            for label in labels {
                let area = Area {
                    x: 20.0,
                    y: 100.0,
                    w: 207.0,
                    h: 1000.0,
                };
                let (lines, _) = wrapped_lines(&m, &area, caps, label, "Ctrl+D");
                assert_eq!(lines.join(" ").trim(), label);
                let row = PanelRow {
                    id: "key:gm_hold".into(),
                    area: Area {
                        h: WRAP_LINE * caps * lines.len() as f32,
                        ..area
                    },
                    ..kind_row("key:gm_hold", label, "Ctrl+D", PanelRowKind::Wrapped)
                };
                let texts = words_of(&one_row(caps, row));
                assert!(
                    texts.iter().all(|t| !t.ends_with('\u{2026}')),
                    "{label:?} at {caps}: {texts:?}"
                );
                // (An empty first line is the key cap's alone: nothing is drawn for it.)
                for line in lines.iter().filter(|line| !line.is_empty()) {
                    assert!(texts.contains(line), "{line:?} at {caps}: {texts:?}");
                }
                assert!(texts.iter().any(|t| t == "Ctrl+D"), "{texts:?}");
            }
        }
        // A wide cap ("not bound") is whole too at 200 %: it takes the room it needs on the
        // first line, and the words run under it over the whole width.
        let area = Area {
            x: 20.0,
            y: 100.0,
            w: 207.0,
            h: 1000.0,
        };
        for detail in ["not bound", "Ctrl+D"] {
            let (lines, detail_w) = wrapped_lines(&m, &area, 19.44, labels[0], detail);
            assert_eq!(lines.join(" ").trim(), labels[0]);
            let row = PanelRow {
                id: "key:gm_hold".into(),
                area: Area {
                    h: WRAP_LINE * 19.44 * lines.len() as f32,
                    ..area
                },
                ..kind_row("key:gm_hold", labels[0], detail, PanelRowKind::Wrapped)
            };
            let texts = words_of(&one_row(19.44, row));
            assert!(
                texts.iter().all(|t| !t.contains('\u{2026}')),
                "{detail:?}: {texts:?}"
            );
            assert!(texts.iter().any(|t| t == detail), "{detail:?}: {texts:?}");
            assert!(detail_w <= area.w);
        }
        // Only the first line leaves the key cap its room; the lines under it run the whole
        // width, so a long label beside a wide cap takes about half the lines it would if
        // every line left it the room, and is whole.
        let label = "the keys panel, every action of the mode and its key";
        let (lines, detail_w) = wrapped_lines(&m, &area, 19.44, label, "not bound");
        assert_eq!(lines.join(" ").trim(), label);
        let inner = area.w - 2.0 * 19.44 * 0.7 * 0.6;
        let narrow = wrap_lines(&m, label, inner - detail_w, 19.44, usize::MAX);
        assert!(lines.len() >= 3, "{lines:?}");
        assert!(
            lines.len() * 2 <= narrow.len() + 1,
            "{:?} lines against {narrow:?}",
            lines
        );
    }

    #[test]
    fn a_foot_line_is_wrapped_whole_and_cut_only_on_its_last_line() {
        let caps = 11.88;
        let foot = |text: &str, warning: bool| {
            one_row(
                caps,
                PanelRow {
                    area: Area {
                        x: 11.5,
                        y: 400.0,
                        w: 219.0,
                        h: WRAP_LINE * caps * FOOT_LINES as f32,
                    },
                    ..kind_row("foot", text, "", PanelRowKind::Foot { warning })
                },
            )
        };
        // A sentence that fits is drawn whole over its lines, at most three.
        let short = "Up and down move the ring; Enter acts.";
        let texts = words_of(&foot(short, false));
        assert_eq!(texts.join(" "), short);
        assert!(texts.len() <= FOOT_LINES);
        // A longer one is cut on its last line only, a refusal in the warning role.
        let long = "Game master: the place is 40 m outside the terrain, whose edge is the nearest \
                     valid place; move the ring there.";
        let texts = words_of(&foot(long, true));
        assert_eq!(texts.len(), FOOT_LINES, "{texts:?}");
        assert!(
            texts[..FOOT_LINES - 1]
                .iter()
                .all(|t| !t.ends_with('\u{2026}'))
                && texts.last().is_some_and(|t| t.ends_with('\u{2026}')),
            "{texts:?}"
        );
        assert!(long.starts_with(&texts[0]), "{}", texts[0]);
    }

    #[test]
    fn a_side_s_swatch_and_a_row_s_cross_lie_inside_their_row() {
        let m = measure();
        let caps = 11.9;
        let row = Area {
            x: 10.0,
            y: 100.0,
            w: 202.5,
            h: CONTROL_LINE * caps,
        };
        let s = swatch(&row, caps);
        assert!(
            s.x >= row.x
                && s.x + s.w <= row.x + row.w * 0.2
                && s.y >= row.y
                && s.y + s.h <= row.y + row.h
                && (s.w - s.h).abs() < 0.01,
            "{s:?}"
        );
        let b = cross_box(&m, &row, caps, "");
        assert!(
            (b.x + b.w - (row.x + row.w - ROW_END * caps)).abs() < 0.01
                && b.y >= row.y
                && b.y + b.h <= row.y + row.h
                && (b.w - b.h).abs() < 0.01,
            "{b:?}"
        );
        // A cross beside a label that leaves room, and under a long one (a label wider than
        // the row wraps, and the cross is on the line under its lines); a side is one line.
        let queued = "1. move to (12, -48)";
        assert_eq!(
            control_lines(&m, 400.0, caps, queued, "", &Control::Cross),
            1
        );
        assert_eq!(
            control_lines(&m, row.w, caps, queued, "", &Control::Cross),
            1
        );
        let inner = 60.0 - ROW_END * caps * 2.0;
        let label_lines = wrap_lines(&m, queued, inner, caps, usize::MAX).len();
        assert!(label_lines >= 2, "{label_lines} lines");
        assert_eq!(
            control_lines(&m, 60.0, caps, queued, "", &Control::Cross),
            label_lines + 1
        );
        let narrow = Area {
            w: 60.0,
            h: CONTROL_LINE * caps * (label_lines + 1) as f32,
            ..row
        };
        let under = cross_box(&m, &narrow, caps, queued);
        assert!(
            under.y >= narrow.y + CONTROL_LINE * caps * label_lines as f32 - 0.01,
            "{under:?}"
        );
        let side = Control::Side {
            hue: Hue::Friend,
            outline: Outline::Round,
        };
        assert_eq!(
            control_lines(&m, row.w, caps, "blue", "3 up, 1 down", &side),
            1
        );
        // Both take a click: a side selects its characters, a cross takes the order off.
        assert!(Control::Cross.takes_click());
        assert!(
            Control::Side {
                hue: Hue::Foe,
                outline: Outline::Bar
            }
            .takes_click()
        );
        // Painted: the side's word and its count after its swatch, the order and its ×.
        let side_row = PanelRow {
            id: "row:0".into(),
            area: row,
            ..kind_row(
                "row:0",
                "blue",
                "3 up, 1 down",
                PanelRowKind::Control {
                    focused: false,
                    control: side.clone(),
                },
            )
        };
        let texts = words_of(&one_row(caps, side_row));
        for word in ["blue", "3 up, 1 down"] {
            assert!(texts.iter().any(|t| t == word), "{word:?}: {texts:?}");
        }
        let cross_row = PanelRow {
            id: "row:0".into(),
            area: row,
            ..kind_row(
                "row:0",
                "1. move to (12, -48)",
                "",
                PanelRowKind::Control {
                    focused: false,
                    control: Control::Cross,
                },
            )
        };
        let texts = words_of(&one_row(caps, cross_row));
        assert!(
            texts.iter().any(|t| t == "1. move to (12, -48)")
                && texts.iter().any(|t| t == "\u{d7}"),
            "{texts:?}"
        );
        // In Flemish Dutch a side's count is long: at 960 x 540 it goes under the name, whole.
        let count = "2 op de been · 0 neergehaald";
        let lines = control_lines(&m, 202.5, 11.88, "blue", count, &side);
        let stack = Stack::of(
            &m,
            side_room(202.5 - ROW_END * 11.88 * 2.0, 11.88),
            11.88,
            "blue",
            count,
        );
        assert_eq!(lines, stack.lines(), "{stack:?}");
        let tall = Area {
            h: CONTROL_LINE * 11.88 * lines as f32,
            ..row
        };
        let side_row = PanelRow {
            id: "row:0".into(),
            area: tall,
            ..kind_row(
                "row:0",
                "blue",
                count,
                PanelRowKind::Control {
                    focused: false,
                    control: Control::Side {
                        hue: Hue::Friend,
                        outline: Outline::Round,
                    },
                },
            )
        };
        let texts = words_of(&one_row(11.88, side_row));
        assert!(texts.iter().any(|t| t == "blue"), "{texts:?}");
        for line in stack.value {
            assert!(texts.contains(&line), "{line:?}: {texts:?}");
        }
        assert!(texts.iter().all(|t| !t.contains('\u{2026}')), "{texts:?}");
    }

    /// A label and its value stand beside each other where they fit a line, and the value goes
    /// under the label where they do not; a label or a value wider than the row wraps, whole.
    #[test]
    fn a_label_and_its_value_stand_beside_each_other_or_the_value_goes_under_the_label() {
        let m = measure();
        let (caps, label, value) = (10.0, "blue and no side, a long one", "none");
        // Both fit a row: beside each other, one line, whatever share each takes (the label
        // is wider than half the row).
        let ends = ROW_END * caps * 2.0;
        let both = m.width(label, caps) + GAP * caps + m.width(value, caps) + ends;
        assert!(m.width(label, caps) > (both - ends) * 0.5);
        let stack = Stack::of(&m, both + 0.5 - ends, caps, label, value);
        assert!(stack.beside && stack.lines() == 1, "{stack:?}");
        assert_eq!(stack.value_line(), 1);
        assert_eq!(
            control_lines(&m, both + 0.5, caps, label, value, &Control::Readout),
            1
        );
        // A hair less: the value under the label, whole.
        let stack = Stack::of(&m, both - 1.0 - ends, caps, label, value);
        assert!(!stack.beside && stack.lines() == 2, "{stack:?}");
        assert_eq!(stack.value, vec!["none".to_string()]);
        assert_eq!(stack.value_line(), 2);
        assert_eq!(
            control_lines(&m, both - 1.0, caps, label, value, &Control::Readout),
            2
        );
        // No value: the label alone, however wide.
        let stack = Stack::of(&m, both - ends, caps, label, "");
        assert!(stack.beside && stack.value.is_empty() && stack.lines() == 1);
        // A label wider than the row wraps, whole; so does a value.
        let narrow = m.width(label, caps) * 0.6;
        let stack = Stack::of(&m, narrow, caps, label, value);
        assert!(stack.label.len() >= 2, "{stack:?}");
        assert_eq!(stack.label.join(" "), label);
        let long = "twelve characters at least and more";
        let stack = Stack::of(&m, narrow, caps, "Entity", long);
        assert_eq!(stack.value.join(" "), long);
        assert!(stack.value.len() >= 2, "{stack:?}");
        assert_eq!(
            control_lines(&m, narrow, caps, "Entity", long, &Control::Readout),
            1 + stack.value.len()
        );
        // Painted at 960 x 540 in Flemish Dutch, as the inspector shows it: the entity's
        // line is laid out as the font draws it and nothing is cut, the value beside the
        // label or under it, whole over its lines.
        for (caps, w) in [(11.88, 202.344), (9.0, 132.5), (23.76, 202.344)] {
            let stack = Stack::of(
                &m,
                w - ROW_END * caps * 2.0,
                caps,
                "Entiteit",
                "Alpha 1 · entiteit 4",
            );
            let frame = one_row(
                caps,
                PanelRow {
                    id: "row:0".into(),
                    area: Area {
                        x: 19.8,
                        y: 30.0,
                        w,
                        h: CONTROL_LINE * caps * stack.lines() as f32,
                    },
                    ..kind_row(
                        "row:0",
                        "Entiteit",
                        "Alpha 1 · entiteit 4",
                        PanelRowKind::Control {
                            focused: false,
                            control: Control::Readout,
                        },
                    )
                },
            );
            let texts = words_of(&frame);
            assert!(
                texts.contains(&"Entiteit".to_string()),
                "caps {caps}: {texts:?}"
            );
            for line in &stack.value {
                assert!(texts.contains(line), "caps {caps}: {line:?}: {texts:?}");
            }
            assert!(
                texts.iter().all(|t| !t.contains('\u{2026}')),
                "caps {caps}: {texts:?}"
            );
        }
    }

    /// A side of a relation row as the sides panel gives it: the blue side, the red side and
    /// no side, each with its name, its short name and the badges' colour and outline.
    fn marks() -> [SideMark; 3] {
        let mark = |name: &str, short: &str, index: usize| SideMark {
            name: name.into(),
            short: short.into(),
            hue: Hue::of_side(index),
            outline: Outline::of_side(index),
        };
        [
            mark("blue", "blue", 0),
            mark("red", "red", 1),
            mark("no side", "none", 2),
        ]
    }

    /// The segments of a relation row: friends, neutral and enemies, in English and in
    /// Flemish Dutch.
    fn choices(dutch: bool) -> Vec<String> {
        let words: [&str; 3] = if dutch {
            ["vrienden", "neutraal", "vijanden"]
        } else {
            ["friends", "neutral", "enemies"]
        };
        words.iter().map(|w| (*w).to_string()).collect()
    }

    /// A relation row of `lines` lines, `width` wide, as a panel places it.
    fn relation_row(width: f32, caps: f32, lines: usize, row: PanelRow) -> PanelRow {
        PanelRow {
            area: Area {
                x: 11.5,
                y: 30.0,
                w: width,
                h: CONTROL_LINE * caps * lines as f32,
            },
            ..row
        }
    }

    /// How many shapes that are not text lie inside `area` (grown by their stroke): a
    /// swatch is a filled shape.
    fn shapes_in(frame: &PanelFrame, area: &Area) -> usize {
        let inside = egui::Rect::from_min_max(
            egui::Pos2::new(area.x - 2.0, area.y - 2.0),
            egui::Pos2::new(area.x + area.w + 2.0, area.y + area.h + 2.0),
        );
        painted_shapes(frame)
            .iter()
            .filter(|shape| !matches!(shape, egui::Shape::Text(_)))
            .filter(|shape| inside.contains_rect(shape.visual_bounding_rect()))
            .count()
    }

    /// The sides panel at 960 x 540 (its rows 202.5 inside its padding, capitals 11.88), at
    /// 640 x 360 (132.5 wide, capitals 9) and with a text twice as tall at 960 x 540.
    const SIZES: [(f32, f32); 3] = [(11.88, 202.5), (9.0, 132.5), (23.76, 202.5)];

    #[test]
    fn a_relation_row_names_both_sides_with_their_swatches_and_never_cuts_a_name() {
        let m = measure();
        let [blue, red, none] = marks();
        let segments = choices(false);
        let relations = [
            ("blue and red", "enemies", blue.clone(), red.clone()),
            ("blue and no side", "", blue.clone(), none.clone()),
            ("red and no side", "", red.clone(), none.clone()),
        ];
        for (caps, width) in SIZES {
            for (label, caption, first, second) in &relations {
                let settable = !caption.is_empty();
                let control = Control::Relation {
                    first: first.clone(),
                    second: second.clone(),
                    segments: if settable {
                        segments.clone()
                    } else {
                        Vec::new()
                    },
                    lit: settable.then_some(2),
                };
                let lines = control_lines(&m, width, caps, label, caption, &control);
                assert!(
                    (if settable { 2 } else { 1 }..=4).contains(&lines),
                    "{label:?} at {caps}: {lines} lines"
                );
                let row = relation_row(
                    width,
                    caps,
                    lines,
                    kind_row(
                        "row:0",
                        label,
                        caption,
                        PanelRowKind::Control {
                            focused: false,
                            control,
                        },
                    ),
                );
                let frame = one_row(caps, row);
                let texts = words_of(&frame);
                // Nothing is cut: never "blue and n...".
                assert!(
                    texts.iter().all(|t| !t.contains('\u{2026}')),
                    "{label:?} at {caps}: {texts:?}"
                );
                // The pair is not drawn as the sentence the console says: the swatches part
                // the names, each drawn after its own swatch.
                assert!(
                    !texts.iter().any(|t| t.contains(" and ")),
                    "{label:?} at {caps}: {texts:?}"
                );
                for mark in [first, second] {
                    let named = texts.iter().any(|t| t == &mark.name || t == &mark.short);
                    assert!(named, "{label:?} at {caps}: {:?}", mark.name);
                }
                // The two swatches: squares on the first line at the row's left and after
                // the first side's name, each with a filled shape of the side's colour.
                let [a, b] = relation_swatches(
                    &m,
                    &frame.row("row:0").unwrap().area,
                    caps,
                    caption,
                    first,
                    second,
                );
                let line1 = CONTROL_LINE * caps;
                assert!(
                    a.w > 0.0
                        && (a.h - a.w).abs() < 0.01
                        && (b.w - a.w).abs() < 0.01
                        && b.x > a.x + a.w
                        && a.y >= 30.0 - 0.01
                        && b.y + b.h <= 30.0 + line1 + 0.01,
                    "{label:?} at {caps}: {a:?} {b:?}"
                );
                assert!(
                    shapes_in(&frame, &a) >= 1 && shapes_in(&frame, &b) >= 1,
                    "{label:?} at {caps}: the swatches are drawn"
                );
                // The caption and the words are whole.
                if !caption.is_empty() {
                    assert!(texts.iter().any(|t| t == caption), "{texts:?}");
                    for word in &segments {
                        assert!(texts.iter().any(|t| t == word), "{label:?}: {texts:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_three_segments_of_a_relation_share_a_line_where_they_fit_and_are_never_under_nine_pixels()
     {
        let m = measure();
        let [blue, red, _none] = marks();
        let relation = |segments: Vec<String>| Control::Relation {
            first: blue.clone(),
            second: red.clone(),
            segments,
            lit: Some(2),
        };
        // The sides panel at 960 x 540 and at 640 x 360, in English: the label line and the
        // lines of its chips, side by side on each, inside the row's ends, each whole and
        // never under nine pixels (at 640 x 360 they are the row's own size, 0.8 of its
        // capitals raised to nine: batch20 drew them 7.2).
        for (caps, width) in [SIZES[0], SIZES[1]] {
            let control = relation(choices(false));
            let word_caps = shrunk(caps, RELATION_CAPS);
            assert!(word_caps >= MIN_CAPS_PX);
            let inner = width - ROW_END * caps * 2.0;
            let chip_lines = segment_lines(&m, inner, word_caps, &choices(false));
            let lines = control_lines(&m, width, caps, "blue and red", "enemies", &control);
            assert_eq!(lines, 1 + chip_lines, "caps {caps}");
            // At 960 x 540 the three share one line (0.8 of the row's capitals, 9.5 pixels).
            if caps == SIZES[0].0 {
                assert_eq!(chip_lines, 1, "caps {caps}");
            }
            let row = relation_row(
                width,
                caps,
                lines,
                kind_row(
                    "row:0",
                    "blue and red",
                    "enemies",
                    PanelRowKind::Control {
                        focused: false,
                        control: control.clone(),
                    },
                ),
            );
            let areas = control.segments_in(&m, &row.area, caps, "blue and red", "enemies");
            assert_eq!(areas.len(), 3, "caps {caps}");
            let line = CONTROL_LINE * caps;
            for a in &areas {
                // A chip is as tall as its words are big: never under nine pixels.
                let chip_caps = a.h / line * caps;
                assert!(chip_caps >= MIN_CAPS_PX - 0.01, "caps {caps}: {a:?}");
                assert!(
                    a.w > 0.0
                        && a.h <= line + 0.01
                        && a.y >= row.area.y + line - 0.01
                        && a.x >= row.area.x
                        && a.x + a.w <= row.area.x + row.area.w + 0.01
                        && a.y + a.h <= row.area.y + row.area.h + 0.01,
                    "caps {caps}: {a:?}"
                );
            }
            // Side by side on each of their lines, in their order, from the row's left; as
            // many lines as the words need.
            let mut chip_lines = 1;
            for pair in areas.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if (a.y - b.y).abs() < 0.01 {
                    assert!(a.x + a.w <= b.x + 0.01, "caps {caps}: {a:?} {b:?}");
                } else {
                    chip_lines += 1;
                    assert!(
                        ((b.x - (row.area.x + ROW_END * caps)).abs() < 0.01),
                        "caps {caps}: {b:?}"
                    );
                }
            }
            assert_eq!(chip_lines, lines - 1, "caps {caps}");
            let texts = words_of(&one_row(caps, row));
            for word in choices(false) {
                assert!(texts.contains(&word), "caps {caps}: {texts:?}");
            }
            assert!(
                texts.iter().all(|t| !t.contains('\u{2026}')),
                "caps {caps}: {texts:?}"
            );
        }
        // A segmented control's own chips are the row's size: as many lines as the three
        // words need there.
        let (caps, width) = SIZES[0];
        let plain = Control::Segmented {
            segments: choices(false),
            lit: Some(2),
        };
        assert_eq!(
            control_lines(&m, width, caps, "blue and red", "enemies", &plain),
            1 + segment_lines(&m, width - ROW_END * caps * 2.0, caps, &choices(false))
        );
        // In Flemish Dutch the words are longer: whole on every line they take, at the three
        // sizes.
        let dutch = relation(choices(true));
        for (caps, width) in SIZES {
            let inner = width - ROW_END * caps * 2.0;
            let lines = control_lines(&m, width, caps, "blue en red", "vijanden", &dutch);
            assert_eq!(
                lines,
                1 + segment_lines(&m, inner, shrunk(caps, RELATION_CAPS), &choices(true)),
                "caps {caps}"
            );
            let row = relation_row(
                width,
                caps,
                lines,
                kind_row(
                    "row:0",
                    "blue en red",
                    "vijanden",
                    PanelRowKind::Control {
                        focused: false,
                        control: dutch.clone(),
                    },
                ),
            );
            let texts = words_of(&one_row(caps, row));
            for word in choices(true) {
                assert!(texts.contains(&word), "caps {caps}: {texts:?}");
            }
            assert!(
                texts.iter().all(|t| !t.contains('\u{2026}')),
                "caps {caps}: {texts:?}"
            );
        }
    }

    #[test]
    fn a_relation_with_no_segment_is_one_line_and_takes_no_click() {
        let m = measure();
        let [blue, _red, none] = marks();
        let control = Control::Relation {
            first: blue.clone(),
            second: none.clone(),
            segments: Vec::new(),
            lit: None,
        };
        assert_eq!(
            control_lines(&m, SIZES[0].1, SIZES[0].0, "", "", &control),
            1
        );
        assert!(!control.takes_click());
        assert!(!control.takes_focus());
        assert!(
            Control::Relation {
                first: blue.clone(),
                second: none.clone(),
                segments: choices(false),
                lit: Some(2),
            }
            .takes_click()
        );
        // A pointer over the pair with nothing to set is over no row that takes a click; over
        // a chip of a relation it is over its row.
        let (caps, _width) = SIZES[0];
        let row = |id: &str, y: f32, control: Control| {
            let lines = match &control {
                Control::Relation { segments, .. } => 1 + segments.len(),
                _ => 1,
            };
            PanelRow {
                id: id.into(),
                area: Area {
                    x: 10.0,
                    y,
                    w: 200.0,
                    h: CONTROL_LINE * caps * lines as f32,
                },
                text: String::new(),
                detail: String::new(),
                kind: PanelRowKind::Control {
                    focused: false,
                    control,
                },
            }
        };
        let settable = Control::Relation {
            first: blue.clone(),
            second: marks()[1].clone(),
            segments: choices(false),
            lit: Some(2),
        };
        let frame = PanelFrame {
            panels: vec![Panel {
                area: Area {
                    x: 0.0,
                    y: 0.0,
                    w: 300.0,
                    h: 300.0,
                },
                title: String::new(),
                caps,
                rows: vec![
                    row("none", 10.0, control),
                    row("pair", 10.0 + CONTROL_LINE * caps, settable.clone()),
                ],
            }],
            pointer: None,
        };
        let [x, y] = frame.row("none").unwrap().area.centre();
        assert_eq!(frame.hit([x, y]), None);
        let places = settable.segments_in(
            &m,
            &frame.row("pair").unwrap().area,
            caps,
            "blue and red",
            "enemies",
        );
        let [x, y] = places[0].centre();
        assert_eq!(frame.hit([x, y]).map(|r| r.id.as_str()), Some("pair"));
    }
}
