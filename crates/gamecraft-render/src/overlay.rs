//! What is drawn over the world at a world anchor, in pixels of the picture: the game
//! master's badges (`docs/design/game-master-ui.md`, §2 *Units in the world: badges*), the
//! lines that join them, and the mode's own lines in the world. It is data, as a panel is
//! ([`crate::panel`]): whoever shows the badges (the game master's mode of the window,
//! `gamecraft-gm`) lays them out in pixels of the frame and hit-tests the same rectangles
//! ([`OverlayFrame::badge_at`]); [`paint`] draws exactly those under the [`Theme`] with the
//! fonts of the interface, and the renderer draws the frame's world lines
//! ([`OverlayFrame::segments`]) with the overlay lines, in the world (depth-tested, so a tree
//! hides them) or over it. The mode holds no colour of its own: a badge names a hue by the
//! palette's roles ([`Hue`]) and a line an [`Ink`]; the theme gives the colour.
//!
//! A badge is a small outlined plate of a constant size on the screen. Its hue says the side
//! through the palette (the player's side the `friend` role, the next the `foe` role, more
//! sides the next of six hues), and so does the shape of its outline (round, a lozenge, a
//! triangle, a square, a hexagon, a bar), so the screen reads under every palette and in
//! greyscale. Inside is a glyph for what the game master must act on (noticed, searching,
//! fighting, down, dead, played); under the plate a health bar while the character is hurt; on
//! the rim a beak the way the character faces; under it a name line for the selected and the
//! hovered; a stem down to the head when the badge was moved up to make room.

use crate::effects::Segment;
use crate::inventory::{Area, galley_capped};
use crate::theme::Theme;
use egui::{Color32, Pos2, Rect, Shape, Stroke, StrokeKind, pos2};
use gamecraft_project::Palette;
use gamecraft_project::hud::Color;
use gamecraft_project::palette::{Chrome, Role};

/// Most characters of a badge's name line; the rest is left out.
pub const MAX_NAME_CHARS: usize = 48;
/// A name line's advance over the height of its capitals: the font's em and a little air, as
/// the HUD's notices have.
pub const NAME_LINE_OVER_CAPS: f32 = crate::inventory::EM_OVER_CAPS + 0.35;

/// The plate's backing, sRGB with alpha: dark, so the hue and the glyph read on any ground.
const PLATE: [f64; 4] = [0.05, 0.055, 0.065, 0.74];
/// The plate's backing of a dead character: fainter.
const PLATE_DEAD: [f64; 4] = [0.05, 0.055, 0.065, 0.45];
/// White: the hovered badge's outline, the glyph and the white ink.
const WHITE: [f64; 4] = [1.0, 1.0, 1.0, 0.96];
/// The slash over a dead character's badge and its glyph.
const GREY: [f64; 4] = [0.78, 0.78, 0.78, 0.95];
/// The words' colour where the palette gives none (those of the menus).
const TEXT: [f64; 4] = [0.925, 0.91, 0.878, 1.0];
/// The health bar's track.
const TRACK: [f64; 4] = [0.0, 0.0, 0.0, 0.65];
/// The sixth hue, sRGB: the palette gives five roles, a sixth side takes a violet of its own.
const VIOLET: [f64; 3] = [0.78, 0.47, 0.95];
/// The dim words where the palette gives none (those of the menus).
const DIM: [f64; 4] = [0.627, 0.62, 0.588, 0.95];
/// How thick a plate's outline is, as a share of its height, at least and at most.
const STROKE_SHARE: f32 = 0.13;
const STROKE_PX: (f32, f32) = (1.0, 2.25);
/// The second outline of a selected badge, pixels outside the first.
const SELECTED_OUT_PX: f32 = 2.0;
/// The dark outline under a name line, pixels.
const TEXT_OUTLINE_PX: f32 = 1.0;
/// The health bar's gap under the plate, pixels: the mode counts it where the name line starts.
pub const BAR_GAP_PX: f32 = 1.0;
/// How wide a character of a name line is, in capitals: measured on the engine's font
/// (2026-12-18) per class of character, for the room two badges keep and for what a click
/// on the words is. The picture lays the words out with its font; the mode counts with this,
/// and a unit test keeps the two together.
pub fn name_char_over_caps(c: char) -> f32 {
    match c {
        'm' => 1.25,
        'w' => 0.98,
        'W' => 1.38,
        'M' => 1.48,
        '@' => 1.12,
        '%' => 1.02,
        ' ' => 0.32,
        'i' | 'j' | 'l' | 't' | 'f' | 'r' | 'I' => 0.38,
        '.' | ',' | ';' | ':' | '\'' | '!' | '·' => 0.34,
        '-' => 0.44,
        c if c.is_ascii_uppercase() => 0.94,
        c if c.is_ascii_digit() => 0.82,
        'n' | 'o' | 'p' | 'q' | 'u' | 'v' | 's' => 0.86,
        'h' | 'k' => 0.75,
        'x' | 'y' | 'z' => 0.7,
        _ => 0.82,
    }
}

/// How wide the name line `text` takes, in capitals: its characters, at most
/// [`MAX_NAME_CHARS`], each as [`name_char_over_caps`] says.
pub fn name_width_caps(text: &str) -> f32 {
    text.chars()
        .take(MAX_NAME_CHARS)
        .map(name_char_over_caps)
        .sum()
}

/// The side of a badge, as a hue through the palette's roles: the player's side the `friend`
/// role, the next side the `foe` role, a third and more the next of six named hues, round
/// again. None of it is a colour of the mode's own: [`Hue::color`] asks the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hue {
    /// The player's side.
    Friend,
    /// The next side.
    Foe,
    Objective,
    Warning,
    Health,
    /// The sixth: the palette gives five roles.
    Violet,
}

impl Hue {
    /// The six, in the order the sides take them.
    pub const ALL: [Hue; 6] = [
        Hue::Friend,
        Hue::Foe,
        Hue::Objective,
        Hue::Warning,
        Hue::Health,
        Hue::Violet,
    ];

    /// The hue of the side of index `index` (the player's side is 0): round again after six.
    pub fn of_side(index: usize) -> Hue {
        Self::ALL
            .get(index % Self::ALL.len())
            .copied()
            .unwrap_or(Hue::Friend)
    }

    /// The hue's sRGB colour under `palette`.
    pub fn color(self, palette: Palette) -> [f64; 3] {
        let colors = palette.colors();
        match self {
            Hue::Friend => colors.friend,
            Hue::Foe => colors.foe,
            Hue::Objective => colors.objective,
            Hue::Warning => colors.warning,
            Hue::Health => colors.health,
            Hue::Violet => VIOLET,
        }
    }
}

/// The shape of a badge's outline, so the screen reads the sides where hues may look alike
/// (a greyscale print, a palette for a kind of colour blindness): round for the player's side,
/// then a lozenge, a triangle, a square, a hexagon, a bar, round again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outline {
    /// The player's side.
    Round,
    Lozenge,
    Triangle,
    Square,
    Hexagon,
    Bar,
}

impl Outline {
    /// The six, in the order the sides take them.
    pub const ALL: [Outline; 6] = [
        Outline::Round,
        Outline::Lozenge,
        Outline::Triangle,
        Outline::Square,
        Outline::Hexagon,
        Outline::Bar,
    ];

    /// The outline of the side of index `index` (the player's side is 0): round again after
    /// six.
    pub fn of_side(index: usize) -> Outline {
        Self::ALL
            .get(index % Self::ALL.len())
            .copied()
            .unwrap_or(Outline::Round)
    }
}

/// What a badge says of its character's order state: only what the game master must act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// The order goes its way.
    None,
    /// Something is noticed.
    Dot,
    /// It searches.
    Dots,
    /// It fights.
    Star,
    /// It is down and alive.
    Cross,
    /// It is dead (over a dim badge).
    Slash,
    /// It is played by an agent: a small triangle pointing right.
    Played,
}

/// What a badge is over: a character by id, or a group by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// A character.
    Character(u64),
    /// A group, as its `group:` tag names it.
    Group(String),
}

/// A name line under a badge: its words, the top of its line and the x it is centred on,
/// pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct NameLine {
    /// The words.
    pub text: String,
    /// The top of the line's capitals, pixels from the top of the picture.
    pub top: f32,
    /// Where the line is centred, pixels from the left.
    pub centre_x: f32,
}

/// One badge, placed in pixels of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Badge {
    /// What it is over.
    pub subject: Subject,
    /// The plate.
    pub area: Area,
    /// What a click on the badge is: the plate with what hangs under it and room round it.
    pub hit: Area,
    /// The point it stands over, pixels: the head, or a group's middle.
    pub head: [f32; 2],
    /// The side's outline.
    pub outline: Outline,
    /// The side's hue.
    pub hue: Hue,
    /// What it says of the order.
    pub glyph: Glyph,
    /// The health bar's fill, 0 to 1, when the band shows one.
    pub health: Option<f32>,
    /// The way the character faces on the screen, a unit vector; the beak stands on the rim
    /// that way. `None` without one.
    pub beak: Option<[f32; 2]>,
    /// The name line, when it has one.
    pub name: Option<NameLine>,
    /// The character is selected: a second outline.
    pub selected: bool,
    /// The pointer rests on it: the plate outlined white.
    pub hovered: bool,
    /// The character is dead: fainter.
    pub dim: bool,
}

/// The ink of a line: a side's hue, white (what the pointer rests on), or the dim words'
/// colour. The theme gives the colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// A side's hue.
    Hue(Hue),
    /// White.
    White,
    /// The menus' dim words.
    Dim,
}

impl Ink {
    /// The ink's colour under `theme`, sRGB with alpha.
    pub fn color(self, theme: &Theme) -> Color {
        match self {
            Ink::Hue(hue) => {
                let [r, g, b] = hue.color(theme.palette);
                [r, g, b, 1.0]
            }
            Ink::White => WHITE,
            Ink::Dim => theme.chrome(Chrome::Dim, DIM),
        }
    }

    /// The ink's colour under `theme` as bytes, for a segment.
    pub fn rgba(self, theme: &Theme) -> [u8; 4] {
        let color = self.color(theme);
        [
            byte(color[0]),
            byte(color[1]),
            byte(color[2]),
            byte(color[3]),
        ]
    }
}

/// A line of the picture, in pixels: a spoke from a group's badge to a member's.
#[derive(Clone, Debug, PartialEq)]
pub struct PixelLine {
    /// From, pixels.
    pub from: [f32; 2],
    /// To, pixels.
    pub to: [f32; 2],
    /// The ink.
    pub ink: Ink,
    /// The thickness, pixels.
    pub width_px: f32,
}

/// A line in the world, drawn with the overlay lines: in the world (depth-tested, so a tree
/// hides it) or over everything ([`OverlayFrame::ground`], [`OverlayFrame::top`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WorldLine {
    /// From, world metres.
    pub from: [f64; 3],
    /// To, world metres.
    pub to: [f64; 3],
    /// The ink.
    pub ink: Ink,
    /// The thickness, pixels.
    pub width_px: f32,
}

impl WorldLine {
    /// The segment the renderer draws under `theme`: `None` when an end is not a number; a
    /// thickness that is not a positive number is one pixel.
    pub fn segment(&self, theme: &Theme) -> Option<Segment> {
        let ends_finite = |end: [f64; 3]| end.iter().all(|v| v.is_finite());
        if !(ends_finite(self.from) && ends_finite(self.to)) {
            return None;
        }
        let width_px = if self.width_px.is_finite() && self.width_px > 0.0 {
            self.width_px
        } else {
            1.0
        };
        Some(Segment {
            from: self.from,
            to: self.to,
            rgba: self.ink.rgba(theme),
            width_px,
        })
    }
}

/// A small plate with a word or a number over a place in the world, at a pixel of the
/// picture: the number of a waiting order over its waypoint, or the word of the order
/// followed. Laid out by the mode, painted over the world, like a badge.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    /// The words; short (a number, an order's word).
    pub text: String,
    /// Where the plate is centred, pixels.
    pub at: [f32; 2],
    /// The side's hue it is outlined in.
    pub hue: Hue,
}

/// What is drawn over the world for a frame: the badges in the order they are painted (the
/// last on top), the lines between them in pixels, the mode's lines in the world, and the
/// tags over places in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlayFrame {
    /// The badges, in the order they are painted.
    pub badges: Vec<Badge>,
    /// The lines of the picture, in pixels: the groups' spokes, the order bar's leader.
    pub lines: Vec<PixelLine>,
    /// The tags over places in the world: the numbers of the waiting orders.
    pub tags: Vec<Tag>,
    /// The lines in the world, hidden by whatever stands before them.
    pub ground: Vec<WorldLine>,
    /// The lines over the world and everything.
    pub top: Vec<WorldLine>,
    /// How many characters in view got no badge: the screen says `+N not marked`.
    pub not_marked: usize,
    /// The capitals of the name lines, pixels.
    pub caps_px: f32,
    /// The health bars' height, pixels.
    pub bar_px: f32,
}

impl OverlayFrame {
    /// The badge a click at `at` (pixels) is on: the one painted last there, on top. `None`
    /// for a point that is not a number or on no badge.
    pub fn badge_at(&self, at: [f32; 2]) -> Option<&Badge> {
        if !(at[0].is_finite() && at[1].is_finite()) {
            return None;
        }
        self.badges.iter().rev().find(|b| b.hit.contains(at))
    }

    /// The badge over `subject`.
    pub fn badge(&self, subject: &Subject) -> Option<&Badge> {
        self.badges.iter().find(|b| &b.subject == subject)
    }

    /// The world lines as segments under `theme`: those in the world (`top` is false) or
    /// those over everything (`top` is true).
    pub fn segments(&self, theme: &Theme, top: bool) -> Vec<Segment> {
        let lines = if top { &self.top } else { &self.ground };
        lines.iter().filter_map(|l| l.segment(theme)).collect()
    }

    /// Whether nothing is to draw.
    pub fn is_empty(&self) -> bool {
        self.badges.is_empty()
            && self.lines.is_empty()
            && self.ground.is_empty()
            && self.top.is_empty()
            && self.tags.is_empty()
    }
}

/// Less than this, a pixel's hundredth, is the rounding of a sum of pixels, not a shared
/// point: a badge laid just above another, as a sum, lands this far from its edge at most.
pub const EDGE_PX: f32 = 0.01;

/// Whether the two rectangles share a point (their edges touching is not sharing, and within
/// [`EDGE_PX`] of touching is not either).
pub fn overlaps(a: &Area, b: &Area) -> bool {
    a.x < b.x + b.w - EDGE_PX
        && b.x < a.x + a.w - EDGE_PX
        && a.y < b.y + b.h - EDGE_PX
        && b.y < a.y + a.h - EDGE_PX
}

/// A share of white as a byte.
fn byte(share: f64) -> u8 {
    (share.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// An sRGB colour with alpha as egui's, its alpha times `alpha`.
fn color32(rgba: [f64; 4], alpha: f32) -> Color32 {
    let a = if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        1.0
    };
    Color32::from_rgba_unmultiplied(
        byte(rgba[0]),
        byte(rgba[1]),
        byte(rgba[2]),
        (f64::from(byte(rgba[3])) / 255.0 * f64::from(a) * 255.0).round() as u8,
    )
}

/// `area` grown by `by` pixels on every side: the room a click has round a badge, or the
/// room two badges keep.
pub fn grown(area: Area, by: f32) -> Area {
    Area {
        x: area.x - by,
        y: area.y - by,
        w: area.w + 2.0 * by,
        h: area.h + 2.0 * by,
    }
}

/// The corners of the outline `outline` round the plate `area`: `None` for the round, the
/// square and the bar, which are drawn as a rounded rectangle ([`rounded`]).
fn corners(outline: Outline, area: Area) -> Option<Vec<Pos2>> {
    let (l, r, t, b) = (area.x, area.x + area.w, area.y, area.y + area.h);
    let (cx, cy) = (area.centre()[0], area.centre()[1]);
    let points: Vec<Pos2> = match outline {
        Outline::Lozenge => vec![pos2(cx, t), pos2(r, cy), pos2(cx, b), pos2(l, cy)],
        Outline::Triangle => vec![pos2(cx, t), pos2(r, b), pos2(l, b)],
        Outline::Hexagon => (0..6)
            .map(|k| {
                let angle = (k as f32) * (core::f32::consts::PI / 3.0);
                let (sin, cos) = angle.sin_cos();
                pos2(cx + (area.w * 0.5) * cos, cy - (area.h * 0.5) * sin)
            })
            .collect(),
        Outline::Round | Outline::Square | Outline::Bar => return None,
    };
    Some(points)
}

/// The rectangle and its corner rounding for the outlines drawn as a rounded rectangle; the
/// bar is a wide, low plate in the middle of `area`.
fn rounded(outline: Outline, area: Area) -> (Rect, f32) {
    let rect = area.rect();
    match outline {
        Outline::Round => (rect, area.h * 0.5),
        Outline::Square => (rect, area.h * 0.14),
        Outline::Bar => {
            let h = area.h * 0.56;
            let low = Rect::from_center_size(rect.center(), egui::vec2(area.w, h));
            (low, h * 0.3)
        }
        // The polygon outlines are not drawn this way; the rectangle is the fallback.
        Outline::Lozenge | Outline::Triangle | Outline::Hexagon => (rect, 0.0),
    }
}

/// One outline of the plate `area` in `shape`: filled with `fill` and stroked with `stroke`
/// (its colour and its thickness), its edge `out` pixels outside the plate's. A panel's
/// side row draws its swatch with it too (`panel::Control::Side`).
pub(crate) fn outline_shape(
    painter: &egui::Painter,
    shape: Outline,
    area: Area,
    out: f32,
    fill: Option<Color32>,
    stroke: Option<(Color32, f32)>,
) {
    let area = grown(area, out);
    match corners(shape, area) {
        Some(points) => {
            let stroke = stroke.map_or(Stroke::NONE, |(color, width)| Stroke::new(width, color));
            painter.add(Shape::convex_polygon(
                points,
                fill.unwrap_or(Color32::TRANSPARENT),
                stroke,
            ));
        }
        None => {
            let (rect, rounding) = rounded(shape, area);
            if let Some(fill) = fill {
                painter.rect_filled(rect, rounding, fill);
            }
            if let Some((color, width)) = stroke {
                // The stroke lies inside the grown rectangle: its outer edge `out` outside
                // the plate's.
                painter.rect_stroke(
                    rect,
                    rounding,
                    Stroke::new(width, color),
                    StrokeKind::Inside,
                );
            }
        }
    }
}

/// Paints a galley with a dark outline under it so it reads on bright grass and on sky (as
/// the HUD's words do).
fn put_text(painter: &egui::Painter, at: Pos2, galley: &std::sync::Arc<egui::Galley>, alpha: f32) {
    let outline = color32([0.0, 0.0, 0.0, 1.0], alpha * 0.8);
    for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let shadow = egui::epaint::TextShape::new(
            at + egui::vec2(dx, dy) * TEXT_OUTLINE_PX,
            galley.clone(),
            outline,
        )
        .with_override_text_color(outline);
        painter.add(shadow);
    }
    painter.galley(at, galley.clone(), Color32::WHITE);
}

/// Draws the badge's glyph at the middle of `area`.
fn glyph(painter: &egui::Painter, glyph: Glyph, area: Area, dim: bool) {
    let (cx, cy) = (area.centre()[0], area.centre()[1]);
    let h = area.h;
    let white = color32(WHITE, if dim { 0.6 } else { 1.0 });
    let dot = (h * 0.17).max(1.4);
    match glyph {
        Glyph::None => {}
        Glyph::Dot => {
            painter.add(Shape::circle_filled(pos2(cx, cy), dot, white));
        }
        Glyph::Dots => {
            let apart = dot * 2.1;
            for dx in [-apart, apart] {
                painter.add(Shape::circle_filled(pos2(cx + dx, cy), dot, white));
            }
        }
        Glyph::Star | Glyph::Cross => {
            let stroke = Stroke::new((h * 0.09).max(1.25), white);
            let reach = h * 0.34;
            let angles: &[f32] = if glyph == Glyph::Star {
                &[0.0, 0.25, 0.5, 0.75]
            } else {
                &[0.0, 0.5]
            };
            for turn in angles {
                let angle = turn * core::f32::consts::TAU;
                let (sin, cos) = angle.sin_cos();
                painter.line_segment(
                    [
                        pos2(cx - reach * cos, cy - reach * sin),
                        pos2(cx + reach * cos, cy + reach * sin),
                    ],
                    stroke,
                );
            }
        }
        Glyph::Slash => {
            let stroke = Stroke::new((h * 0.11).max(1.25), color32(GREY, 0.95));
            painter.line_segment(
                [
                    pos2(area.x + area.w * 0.14, area.y + area.h * 0.86),
                    pos2(area.x + area.w * 0.86, area.y + area.h * 0.14),
                ],
                stroke,
            );
        }
        Glyph::Played => {
            let (reach, half) = (h * 0.3, h * 0.27);
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(cx - reach * 0.7, cy - half),
                    pos2(cx - reach * 0.7, cy + half),
                    pos2(cx + reach, cy),
                ],
                white,
                Stroke::NONE,
            ));
        }
    }
}

/// Paints one badge: its stem, the second outline of a selected one, the health bar, the
/// plate in its outline and hue, the glyph, the beak and the name line.
fn paint_badge(painter: &egui::Painter, badge: &Badge, frame: &OverlayFrame, theme: &Theme) {
    let area = badge.area;
    if !(area.w.is_finite() && area.h.is_finite() && area.w > 0.0 && area.h > 0.0) {
        return;
    }
    let stroke = (area.h * STROKE_SHARE).clamp(STROKE_PX.0, STROKE_PX.1);
    let alpha = if badge.dim { 0.55 } else { 1.0 };
    let hue = color32(
        {
            let [r, g, b] = badge.hue.color(theme.palette);
            [r, g, b, 1.0]
        },
        alpha,
    );
    let ink = if badge.hovered {
        color32(WHITE, 1.0)
    } else {
        hue
    };
    let (cx, bottom) = (area.centre()[0], area.y + area.h);
    // The stem from the head to the plate, when the badge was moved up to make room.
    if badge.head[0].is_finite() && badge.head[1].is_finite() && badge.head[1] > bottom + 1.5 {
        painter.line_segment(
            [pos2(cx, bottom), pos2(badge.head[0], badge.head[1])],
            Stroke::new(1.0, hue),
        );
    }
    // A selected badge: a second outline two pixels outside, in its hue.
    if badge.selected {
        outline_shape(
            painter,
            badge.outline,
            area,
            SELECTED_OUT_PX + stroke,
            None,
            Some((hue, stroke)),
        );
    }
    // The health bar under the plate: a dark track and the fill in the health role.
    if let Some(fill) = badge.health
        && frame.bar_px.is_finite()
        && frame.bar_px > 0.0
    {
        let bar = Rect::from_min_size(
            pos2(area.x, bottom + BAR_GAP_PX),
            egui::vec2(area.w, frame.bar_px),
        );
        painter.rect_filled(bar, 0.0, color32(TRACK, 1.0));
        let share = if fill.is_finite() {
            fill.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if share > 0.0 {
            let [r, g, b, _] = theme.palette.colors().role(Role::Health, 1.0);
            painter.rect_filled(
                Rect::from_min_size(bar.min, egui::vec2(bar.width() * share, bar.height())),
                0.0,
                color32([r, g, b, 1.0], 1.0),
            );
        }
    }
    // The plate: dark, outlined in the hue (white while hovered).
    let backing = color32(if badge.dim { PLATE_DEAD } else { PLATE }, 1.0);
    outline_shape(
        painter,
        badge.outline,
        area,
        0.0,
        Some(backing),
        Some((ink, stroke)),
    );
    glyph(painter, badge.glyph, area, badge.dim);
    // The beak: a small filled triangle on the rim, pointing the way the character faces.
    if let Some(way) = badge.beak {
        let (dx, dy) = (way[0], way[1]);
        let length = (dx * dx + dy * dy).sqrt();
        if dx.is_finite() && dy.is_finite() && length > 1e-3 {
            let (ux, uy) = (dx / length, dy / length);
            // Where the way leaves the plate's rectangle: its rim.
            let t_x = (area.w * 0.5) / ux.abs().max(1e-6);
            let t_y = (area.h * 0.5) / uy.abs().max(1e-6);
            let t = t_x.min(t_y);
            let centre = pos2(area.centre()[0], area.centre()[1]);
            let tip = pos2(centre.x + ux * t, centre.y + uy * t);
            let (px, py) = (-uy, ux);
            let half = area.h * 0.2;
            let base = pos2(tip.x - ux * area.h * 0.1, tip.y - uy * area.h * 0.1);
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(base.x + px * half, base.y + py * half),
                    pos2(base.x - px * half, base.y - py * half),
                    pos2(tip.x + ux * area.h * 0.32, tip.y + uy * area.h * 0.32),
                ],
                hue,
                Stroke::NONE,
            ));
        }
    }
    // The name line under the badge.
    if let Some(name) = &badge.name
        && name.top.is_finite()
        && name.centre_x.is_finite()
        && frame.caps_px.is_finite()
        && frame.caps_px > 0.0
    {
        let color = color32(
            theme.chrome(Chrome::Text, TEXT),
            if badge.dim { 0.7 } else { 1.0 },
        );
        let galley = galley_capped(painter, &name.text, frame.caps_px, color, MAX_NAME_CHARS);
        let size = galley.size();
        // The galley's box is taller than the capitals: centre it on them.
        let at = pos2(
            name.centre_x - size.x * 0.5,
            name.top - (size.y - frame.caps_px) * 0.5,
        );
        put_text(painter, at, &galley, color.a() as f32 / 255.0);
    }
}

/// Paints the frame on the picture: the lines over the world first, then every badge in its
/// order (the last on top). A colour that names a hue or a role takes the palette's; every
/// text is scaled, as the mode laid it out.
pub fn paint(painter: &egui::Painter, frame: &OverlayFrame, theme: &Theme) {
    for line in &frame.lines {
        let from = pos2(line.from[0], line.from[1]);
        let to = pos2(line.to[0], line.to[1]);
        if !(from.x.is_finite() && from.y.is_finite() && to.x.is_finite() && to.y.is_finite()) {
            continue;
        }
        let width = if line.width_px.is_finite() && line.width_px > 0.0 {
            line.width_px
        } else {
            1.0
        };
        painter.line_segment(
            [from, to],
            Stroke::new(width, color32(line.ink.color(theme), 1.0)),
        );
    }
    for badge in &frame.badges {
        paint_badge(painter, badge, frame, theme);
    }
    for tag in &frame.tags {
        paint_tag(painter, tag, frame, theme);
    }
}

/// Paints a tag: a dark plate outlined in its hue, its word in the middle, over the world.
fn paint_tag(painter: &egui::Painter, tag: &Tag, frame: &OverlayFrame, theme: &Theme) {
    if !(tag.at[0].is_finite() && tag.at[1].is_finite()) || tag.text.is_empty() {
        return;
    }
    let caps = if frame.caps_px.is_finite() && frame.caps_px > 0.0 {
        frame.caps_px
    } else {
        return;
    };
    let color = color32(theme.chrome(Chrome::Text, TEXT), 1.0);
    let galley = galley_capped(painter, &tag.text, caps, color, MAX_NAME_CHARS);
    let size = galley.size();
    // The plate round the word: its padding is a share of the capitals.
    let pad = caps * 0.45;
    let plate = Area {
        x: tag.at[0] - size.x * 0.5 - pad,
        y: tag.at[1] - caps * 0.5 - pad,
        w: size.x + pad * 2.0,
        h: caps + pad * 2.0,
    };
    let [r, g, b] = tag.hue.color(theme.palette);
    let hue = color32([r, g, b, 1.0], 1.0);
    outline_shape(
        painter,
        Outline::Round,
        plate,
        0.0,
        Some(color32(PLATE, 1.0)),
        Some((hue, STROKE_PX.1)),
    );
    let at = pos2(
        plate.centre()[0] - size.x * 0.5,
        plate.centre()[1] - size.y * 0.5,
    );
    put_text(painter, at, &galley, color.a() as f32 / 255.0);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;

    fn badge(subject: Subject, at: [f32; 2]) -> Badge {
        Badge {
            subject,
            area: Area {
                x: at[0] - 9.0,
                y: at[1] - 20.0,
                w: 18.0,
                h: 11.0,
            },
            hit: grown(
                Area {
                    x: at[0] - 9.0,
                    y: at[1] - 20.0,
                    w: 18.0,
                    h: 11.0,
                },
                2.0,
            ),
            head: at,
            outline: Outline::Round,
            hue: Hue::Friend,
            glyph: Glyph::Dot,
            health: None,
            beak: None,
            name: None,
            selected: false,
            hovered: false,
            dim: false,
        }
    }

    /// What a frame paints on a context with the engine's fonts: the texts, and how many
    /// triangles its shapes tessellate into (egui batches them into few meshes).
    struct Painted {
        texts: Vec<String>,
        triangles: usize,
    }

    fn painted(frame: &OverlayFrame) -> Painted {
        let ctx = crate::ui::engine_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 180.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            paint(&ui.painter().clone(), frame, &Theme::default());
        });
        let shapes = std::mem::take(&mut output.shapes);
        // The dark outlines under a text are texts with an override colour.
        let texts = shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(t) if t.override_text_color.is_none() => {
                    Some(t.galley.text().to_string())
                }
                _ => None,
            })
            .collect();
        let triangles = ctx
            .tessellate(shapes, output.pixels_per_point)
            .iter()
            .filter_map(|primitive| match &primitive.primitive {
                egui::epaint::Primitive::Mesh(mesh) => Some(mesh.indices.len() / 3),
                _ => None,
            })
            .sum();
        // The font's glyphs are not uploaded here: nothing of the frame is kept.
        output.textures_delta.clear();
        Painted { texts, triangles }
    }

    #[test]
    fn what_a_badge_costs_is_counted_and_stays_under_its_bounds() {
        // What a badge costs, counted as triangles of the interface's pass (AGENTS.md rule
        // 18). The design sketched three quads and eight lines a badge; a plate whose outline
        // is rounded with round joins costs more: 316 plain, 555 with everything, on the
        // 18th of December 2026. Two hundred of them are a hundred thousand triangles in one
        // batch, nothing next to the world's pass. The bounds keep a later edit from doubling
        // it unknowingly; a line of text is counted apart, eight triangles a letter (220 for
        // the 28 of "Bravo 2 · bravo · hold · down").
        let frame_of = |named: bool, everything: bool| {
            let mut frame = OverlayFrame {
                caps_px: 11.2,
                bar_px: 3.24,
                ..OverlayFrame::default()
            };
            let mut b = badge(Subject::Character(7), [160.0, 120.0]);
            if everything {
                b.glyph = Glyph::Cross;
                b.health = Some(0.0);
                b.beak = Some([0.6, 0.8]);
                b.selected = true;
                b.hovered = true;
            }
            if named {
                b.name = Some(NameLine {
                    text: "Bravo 2 · bravo · hold · down".into(),
                    top: 104.0,
                    centre_x: 160.0,
                });
            }
            frame.badges.push(b);
            frame
        };
        let plain = painted(&frame_of(false, false)).triangles;
        let full = painted(&frame_of(false, true)).triangles;
        let named = painted(&frame_of(true, false)).triangles;
        let letters = "Bravo 2 · bravo · hold · down".chars().count();
        println!("a badge: {plain} triangles plain, {full} with everything, {named} with its name");
        assert!(plain <= 330, "a plain badge: {plain}");
        assert!(
            full <= 570,
            "selected, hovered, down, a bar and a beak: {full}"
        );
        assert!(
            named - plain <= 8 * letters,
            "a letter at most eight triangles (220 for 28 that day): {}",
            named - plain
        );
    }

    #[test]
    fn edges_that_touch_after_a_sum_do_not_share_a_point() {
        // A badge with a bar, laid just above another one from 150 m up (a picture of the
        // 18th of December 2026): the sum of its top, its height and the room round it came
        // out a hundred-thousandth of a pixel over the other's edge, and the badge took the
        // same step again and again until it was counted as not marked.
        let over = Area {
            x: 440.61526,
            y: 247.26216,
            w: 121.61,
            h: 28.55,
        };
        let (block_h, room) = (15.04_f32, 1.0_f32);
        let top = over.y - room - block_h;
        let laid = grown(
            Area {
                x: 440.61526,
                y: top,
                w: 18.36,
                h: block_h,
            },
            room,
        );
        assert!(
            laid.y + laid.h > over.y,
            "the sum rounds up: {}",
            laid.y + laid.h - over.y
        );
        assert!(!overlaps(&laid, &over));
        assert!(!overlaps(&over, &laid));
        // Sharing a point is sharing: a pixel into it.
        let into = Area {
            y: over.y - 1.0,
            h: 2.0,
            ..over
        };
        assert!(overlaps(&into, &over));
    }

    #[test]
    fn the_estimated_width_of_a_name_line_covers_what_the_font_draws() {
        // The mode keeps room for a name line with [`name_width_caps`], without a font: the
        // estimate is at least what the engine's font draws (two lines never cross) and not
        // twice that (badges are not pushed apart for nothing).
        let ctx = crate::ui::engine_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 180.0),
            )),
            ..Default::default()
        };
        let samples = [
            "Alpha 1 · alpha · hold",
            "Bravo 2 · bravo · hold · down, bleeds out in 42 s",
            "group-1 · 12 up",
            "iiiiiiiiii · move, 1 waiting",
            "WWWWWWWWWW · patrol",
            "0123456789",
            " abcdefghijklmnopqrstuvwxyz",
            " ABCDEFGHIJKLMNOPQRSTUVWXYZ",
            " .,;:'!·-",
            " mwMW@%",
            " aaaabbbbccccddddeeeeffffgggg",
            " hhhhiiiijjjjkkkkllll",
            " mmmmmmmmmmmmmmmm",
            " nnnnooooppppqqqqrrrr",
            " ssssttttuuuuvvvvwwww",
            " xxxxyyyyzzzz",
        ];
        let mut drawn = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            for text in samples {
                let galley = crate::inventory::galley_capped(
                    &ui.painter().clone(),
                    text,
                    14.0,
                    egui::Color32::WHITE,
                    MAX_NAME_CHARS,
                );
                drawn.push(galley.size().x / 14.0);
            }
        });
        output.textures_delta.clear();
        for (text, real) in samples.iter().zip(drawn) {
            let estimate = name_width_caps(text);
            println!("{text:?}: drawn {real:.2} caps, estimated {estimate:.2}");
            assert!(
                estimate >= real * 0.93,
                "{text:?}: the estimate {estimate:.2} is far under the drawn {real:.2}"
            );
            assert!(
                estimate <= real * 1.15,
                "{text:?}: the estimate {estimate:.2} is far over the drawn {real:.2}"
            );
        }
    }

    #[test]
    fn a_badge_paints_its_plate_its_glyph_and_its_name_and_nothing_without_them() {
        let nothing = painted(&OverlayFrame::default());
        assert!(
            nothing.texts.is_empty() && nothing.triangles == 0,
            "nothing to draw, nothing drawn"
        );
        let mut frame = OverlayFrame {
            caps_px: 14.0,
            bar_px: 3.0,
            ..OverlayFrame::default()
        };
        let mut one = badge(Subject::Character(7), [160.0, 90.0]);
        one.name = Some(NameLine {
            text: "Bravo 2 · group-1 · move".into(),
            top: 72.0,
            centre_x: 160.0,
        });
        frame.badges.push(one);
        let shapes = painted(&frame);
        assert_eq!(
            shapes.texts,
            ["Bravo 2 · group-1 · move"],
            "the name line once in its own colour (its four outlines carry an override)"
        );
        let filled = shapes.triangles;
        assert!(
            filled >= 12,
            "the plate, the glyph and the name's triangles: {filled}"
        );
        // A name line too long is cut to its cap of characters.
        let mut long = badge(Subject::Character(8), [160.0, 90.0]);
        long.name = Some(NameLine {
            text: "x".repeat(MAX_NAME_CHARS + 20),
            top: 72.0,
            centre_x: 160.0,
        });
        let mut frame = OverlayFrame {
            caps_px: 14.0,
            ..OverlayFrame::default()
        };
        frame.badges.push(long);
        let names = painted(&frame).texts;
        assert_eq!(names[0].chars().count(), MAX_NAME_CHARS);
        // Every outline and glyph paints without a panic, selected, hovered, dim, with a bar
        // and a beak; a line that is not a number paints nothing.
        for (outline, hue) in Outline::ALL.iter().zip(Hue::ALL) {
            for glyph in [
                Glyph::None,
                Glyph::Dot,
                Glyph::Dots,
                Glyph::Star,
                Glyph::Cross,
                Glyph::Slash,
                Glyph::Played,
            ] {
                let mut many = OverlayFrame {
                    caps_px: 11.0,
                    bar_px: 3.0,
                    ..OverlayFrame::default()
                };
                let mut b = badge(Subject::Group("g".into()), [160.0, 120.0]);
                b.outline = *outline;
                b.hue = hue;
                b.glyph = glyph;
                b.selected = true;
                b.hovered = glyph == Glyph::Dot;
                b.dim = glyph == Glyph::Slash;
                b.health = Some(0.4);
                b.beak = Some([1.0, 0.0]);
                many.badges.push(b);
                many.lines.push(PixelLine {
                    from: [160.0, 100.0],
                    to: [f32::NAN, 50.0],
                    ink: Ink::Hue(hue),
                    width_px: 1.0,
                });
                many.lines.push(PixelLine {
                    from: [160.0, 100.0],
                    to: [200.0, 50.0],
                    ink: Ink::Hue(hue),
                    width_px: 1.0,
                });
                let drawn = painted(&many);
                assert!(drawn.triangles > 0, "{outline:?} {glyph:?}");
                println!("{outline:?} {glyph:?}: {} triangles", drawn.triangles);
            }
        }
        // A badge without an area paints nothing.
        let mut none = OverlayFrame::default();
        let mut tiny = badge(Subject::Character(9), [10.0, 10.0]);
        tiny.area.w = 0.0;
        none.badges.push(tiny);
        let none = painted(&none);
        assert!(none.triangles == 0 && none.texts.is_empty());
    }
}
