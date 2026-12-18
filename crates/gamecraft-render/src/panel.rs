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

    /// What [`paint`] paints of one row, without a GPU: each text's words, its left edge
    /// and its width.
    fn painted(row: PanelRow, caps: f32) -> Vec<(String, f32, f32)> {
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
        let long = name(&painted(tile("A name far too long for the tile"), caps));
        assert!(long.0.ends_with('…'), "{long:?}");
        assert!(
            long.0.chars().count() >= 8,
            "most of the tile is used: {long:?}"
        );
        assert!(
            inside(&long),
            "the cut name leaves the tile's inset: {long:?}"
        );
        let short = name(&painted(tile("Marker"), caps));
        assert_eq!(short.0, "Marker");
        assert!(
            inside(&short),
            "the whole name leaves the tile's inset: {short:?}"
        );
    }
}
