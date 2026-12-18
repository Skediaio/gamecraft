//! A panel of rows drawn over the frame beside the world: a title, headings, lines and rows
//! that take a click. It is data: whoever shows the panel (the game master's mode of the
//! window, `gamecraft-gm`) lays it out in pixels without egui, and hit-tests the same
//! rectangles ([`PanelFrame::hit`]); [`paint`] draws exactly those under the [`Theme`], with
//! the fonts of the interface. Unlike a menu it does not dim or cover the picture: the world
//! stays in view and takes the clicks beside it.

use crate::inventory::{Area, color32, text_at, text_right_cut, title_at};
use crate::theme::Theme;
use egui::Color32;
use gamecraft_project::palette::Chrome;

/// The colours of the words where the palette gives none (those of the menus).
const TEXT: [f64; 4] = [0.925, 0.91, 0.878, 1.0];
const DIM: [f64; 4] = [0.627, 0.62, 0.588, 1.0];
/// The row chosen, and the row under the pointer.
const CHOSEN: [u8; 4] = [255, 214, 120, 255];
const CHOSEN_FILL: [u8; 4] = [90, 70, 30, 170];
const HOVER: [u8; 4] = [52, 56, 64, 220];
/// How opaque the panel is over the world.
const PANEL_ALPHA: f32 = 0.88;

/// What a row of a panel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Its title.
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

    /// The row that takes a click at the point, if one does (the top-most panel's).
    pub fn hit(&self, at: [f32; 2]) -> Option<&PanelRow> {
        let panel = self.panels.iter().rev().find(|p| p.area.contains(at))?;
        panel
            .rows
            .iter()
            .find(|row| matches!(row.kind, PanelRowKind::Choice { .. }) && row.area.contains(at))
    }

    /// The row of an id, for a test.
    pub fn row(&self, id: &str) -> Option<&PanelRow> {
        self.panels
            .iter()
            .flat_map(|p| p.rows.iter())
            .find(|row| row.id == id)
    }
}

fn rgba([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Draws the panels on the picture.
pub fn paint(painter: &egui::Painter, frame: &PanelFrame, theme: &Theme) {
    let text = color32(theme.chrome(Chrome::Text, TEXT), 1.0);
    let dim = color32(theme.chrome(Chrome::Dim, DIM), 1.0);
    for panel in &frame.panels {
        let caps = panel.caps;
        if !(caps.is_finite() && caps > 0.0) {
            continue;
        }
        let round = caps * 0.35;
        let pad = caps * 0.7;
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
        title_at(
            painter,
            &panel.title,
            (panel.area.x + pad, panel.area.y + caps * 1.6),
            caps * 1.25,
            text,
            panel.area.w - pad * 2.0,
        );
        for row in &panel.rows {
            let mid = row.area.centre()[1];
            let left = row.area.x + pad * 0.6;
            let right = row.area.x + row.area.w - pad * 0.6;
            let hovered = frame.pointer.is_some_and(|at| row.area.contains(at));
            let (ink, size) = match row.kind {
                PanelRowKind::Heading => (dim, caps * 0.8),
                PanelRowKind::Line => (dim, caps),
                PanelRowKind::Field => {
                    painter.rect_stroke(
                        row.area.rect(),
                        round,
                        egui::Stroke::new(1.0, dim),
                        egui::StrokeKind::Inside,
                    );
                    (text, caps)
                }
                PanelRowKind::Choice { chosen } => {
                    if chosen {
                        painter.rect_filled(row.area.rect(), round, rgba(CHOSEN_FILL));
                    } else if hovered {
                        painter.rect_filled(row.area.rect(), round, rgba(HOVER));
                    }
                    (if chosen { rgba(CHOSEN) } else { text }, caps)
                }
            };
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
    }
}
