//! Draws a HUD profile over the frame (`docs/design/hud.md`): what the profile shows for the
//! player character ([`gamecraft_project::hud::Shown`], worked out by the engine without
//! pixels), so a window and a headless picture draw the same HUD.
//!
//! The widgets (text, icon, bar, compass tape, prompt, marker, notices) are painted with egui
//! ([`paint`], through [`crate::ui`]): its font system draws the text, so every glyph works.
//! Positions and sizes are shares of the frame's height, so the picture's size does not matter;
//! a text's `size` is the height of its capitals, the font is sized to match. A `notices`
//! widget stacks the notices the engine shows for the character, the newest first, each in
//! its role's colour, fading over the last `fade_s` seconds before it goes.
//!
//! An `arc` widget is not painted over the frame but drawn in the world ([`arc_segments`]): a
//! dotted line through its points, hidden behind whatever stands between it and the eye, as
//! the body it predicts would be.
//!
//! The screen effects stay full-frame passes of the renderer ([`effect_quads`], sprite quads of
//! the engine's white pixel drawn under the widgets). Two are approximations of what a
//! filtering pass would do: `desaturate` is a grey veil (it lowers contrast and colour, it does
//! not convert to luminance) and `blur` is a haze with a soft edge (the frame is not
//! filtered). `vignette`, `veil` and `flash` are drawn as they say.

use crate::effects::Segment;
use crate::held_view::Quad;
use crate::inventory::{MAX_SENTENCE_CHARS, cut_capped, galley_capped};
use crate::sprites::WHITE;
use crate::theme::Theme;
use egui::{Color32, Pos2, Rect, Stroke, StrokeKind, TextureId, Vec2};
use gamecraft_math::Portable;
#[cfg(test)]
use gamecraft_project::Palette;
use gamecraft_project::hud::{Effect, Kind, Profile, Shown, Widget};
#[cfg(test)]
use gamecraft_project::palette::{Chrome, Role};
use std::sync::Arc;

/// The share of the way from one point of an arc to the next that a dot covers.
const ARC_DOT_SHARE: f64 = 0.45;
/// How much of its alpha an arc keeps at its far end (it starts at the widget colour's).
const ARC_FAR_ALPHA: f64 = 0.65;
/// An arc's thickness in pixels, at least and at most, whatever the frame's height.
const ARC_PX: (f32, f32) = (2.5, 12.0);

/// The dotted lines of the `arc` widgets `frame` draws, in the world: one short dash per step
/// between its points, in the widget's colour (a colour that names a role takes the
/// palette's), thinning its alpha toward the far end of the arc. A picture `height_px` pixels
/// tall sizes them, as [`paint`] sizes the widgets. Nothing for a frame without a drawn arc.
pub fn arc_segments(frame: &HudFrame, theme: &Theme, height_px: u32) -> Vec<Segment> {
    let mut out = Vec::new();
    for shown in frame.shown.iter().filter(|s| s.drawn) {
        let Some(widget) = frame.profile.widgets.get(shown.index) else {
            continue;
        };
        let Kind::Arc { color, role } = &widget.kind else {
            continue;
        };
        let [r, g, b, a] = theme.color(*role, *color);
        let width_px =
            (theme.scale(widget.size as f32) * height_px as f32).clamp(ARC_PX.0, ARC_PX.1);
        let last = shown.points.len().saturating_sub(2);
        for (i, step) in shown.points.windows(2).enumerate() {
            let [from, to] = step else {
                continue;
            };
            // The far end of the arc keeps `ARC_FAR_ALPHA` of the colour's alpha.
            let along = if last > 0 {
                i as f64 / last as f64
            } else {
                0.0
            };
            let fade = 1.0 - (1.0 - ARC_FAR_ALPHA) * along;
            out.push(Segment {
                from: *from,
                to: [
                    from[0] + (to[0] - from[0]) * ARC_DOT_SHARE,
                    from[1] + (to[1] - from[1]) * ARC_DOT_SHARE,
                    from[2] + (to[2] - from[2]) * ARC_DOT_SHARE,
                ],
                rgba: [
                    (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (b.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (a.clamp(0.0, 1.0) * fade * 255.0).round() as u8,
                ],
                width_px,
            });
        }
    }
    out
}

/// Finds a pack image: its egui texture and pixel size, `None` for one the host did not load.
pub type ImageLookup<'a> = dyn FnMut(&str) -> Option<(TextureId, [f32; 2])> + 'a;

/// What to draw: the profile and what each of its widgets shows.
#[derive(Clone, Debug)]
pub struct HudFrame {
    /// The profile whose widgets these are.
    pub profile: Arc<Profile>,
    /// One entry per widget, in the profile's order ([`gamecraft_project::hud::evaluate`]).
    pub shown: Vec<Shown>,
}

/// Most characters of a line; the rest is left out.
pub const MAX_CHARS: usize = 64;
/// The widest a line is, as a share of the frame's width; a longer one shrinks to fit.
const MAX_WIDTH_SHARE: f32 = 0.9;
/// The font's em size over the height of its capitals (the `size` of a text widget), as
/// [`crate::inventory::EM_OVER_CAPS`]: a notices line's advance is counted in it.
const EM_OVER_CAPS: f32 = crate::inventory::EM_OVER_CAPS;
/// The padding of a backing round its text, in capital heights.
const BACKING_PAD: f32 = 0.35;
/// How far the dark outline under a text reaches, pixels, and how opaque it is.
const OUTLINE_PX: f32 = 1.5;
const OUTLINE_ALPHA: f32 = 0.75;
/// How deep a vignette reaches into the frame, as a share of its height, and the bands it is
/// built of: the more, the smoother its fall-off.
const VIGNETTE_DEPTH: f64 = 0.3;
const VIGNETTE_BANDS: u32 = 24;
/// How strong the approximations are at strength 1.
const DESATURATE_VEIL: f64 = 0.55;
const BLUR_HAZE: f64 = 0.35;
const BLUR_EDGE: f64 = 0.5;
/// The key's frame round its name, in capital heights, and the gap before the words.
const KEY_FRAME: f32 = 1.9;
const KEY_GAP: f32 = 0.6;
/// The hit marker's ticks (without an image): from and to the centre, in shares of the size.
const MARKER_NEAR: f32 = 0.35;
const MARKER_FAR: f32 = 0.9;
/// A notices line's advance over the height of its capitals: the font's em and a little air.
const NOTICE_LINE_OVER_CAPS: f32 = EM_OVER_CAPS + 0.35;
/// A compass tape's ticks: every this many degrees, a medium one every `MEDIUM_EVERY_DEG` and
/// a number every `NUMBER_EVERY_DEG`.
const TICK_DEG: f64 = 5.0;
const MEDIUM_EVERY_DEG: f64 = 15.0;
const NUMBER_EVERY_DEG: f64 = 30.0;

/// sRGB (0 to 1) to linear light.
fn linear(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).ppowf(2.4)
    }
}

/// The quad tint of a colour written in sRGB: linear red, green and blue, and the alpha
/// apart (it is the quad's opacity).
fn tint_of(color: [f64; 4]) -> ([f64; 4], f64) {
    (
        [linear(color[0]), linear(color[1]), linear(color[2]), 1.0],
        color[3].clamp(0.0, 1.0),
    )
}

/// A rectangle of the engine's white pixel, `x0..x1` by `y0..y1`, in a colour with `scale`
/// times its alpha. Nothing for one with no area.
fn rect(out: &mut Vec<Quad>, [x0, y0, x1, y1]: [f64; 4], color: [f64; 4], scale: f64) {
    if !(x1 > x0 && y1 > y0 && [x0, y0, x1, y1].iter().all(|v| v.is_finite())) {
        return;
    }
    let (tint, alpha) = tint_of(color);
    let alpha = alpha * scale.clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    out.push(
        Quad::new(
            WHITE,
            [[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            [[0.5, 0.5]; 4],
            alpha,
        )
        .tinted(tint),
    );
}

/// The quads of the screen effects of `frame` on a picture of `size` pixels, in the order to
/// draw them (under the widgets); an effect whose colour names a role takes the palette's.
pub fn effect_quads(frame: &HudFrame, size: [f64; 2], theme: &Theme) -> Vec<Quad> {
    let mut out = Vec::new();
    if !(size[0] > 0.0 && size[1] > 0.0 && size[0].is_finite() && size[1].is_finite()) {
        return out;
    }
    for shown in frame.shown.iter().filter(|s| s.drawn) {
        if let Some(Widget {
            kind:
                Kind::ScreenEffect {
                    effect,
                    color,
                    role,
                    ..
                },
            ..
        }) = frame.profile.widgets.get(shown.index)
        {
            screen_effect(
                &mut out,
                *effect,
                theme.color(*role, *color),
                shown.strength.unwrap_or(0.0),
                size,
            );
        }
    }
    out
}

/// The images of the hit markers that are drawn ([`paint_markers`]), for the host to load.
pub fn marker_images(frame: &HudFrame) -> Vec<String> {
    frame
        .shown
        .iter()
        .filter(|s| s.drawn)
        .filter(|s| {
            matches!(
                frame.profile.widgets.get(s.index).map(|w| &w.kind),
                Some(Kind::Marker { .. })
            )
        })
        .filter_map(|s| s.image.clone())
        .collect()
}

/// Whether `frame` has widgets that [`paint`] draws (everything but screen effects).
pub fn has_widgets(frame: &HudFrame) -> bool {
    frame.shown.iter().filter(|s| s.drawn).any(|s| {
        !matches!(
            frame.profile.widgets.get(s.index).map(|w| &w.kind),
            Some(Kind::ScreenEffect { .. }) | Some(Kind::Arc { .. }) | None
        )
    })
}

/// The images of the profile's widgets that are drawn, for the host to load as egui textures
/// before [`paint`].
pub fn images(frame: &HudFrame) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for shown in frame.shown.iter().filter(|s| s.drawn) {
        let Some(widget) = frame.profile.widgets.get(shown.index) else {
            continue;
        };
        let own = match &widget.kind {
            Kind::Prompt { image, .. } => image.clone(),
            Kind::Marker { .. } | Kind::Icon { .. } => shown.image.clone(),
            _ => None,
        };
        if let Some(path) = own
            && !out.contains(&path)
        {
            out.push(path);
        }
    }
    out
}

fn color32(color: [f64; 4], scale: f32) -> Color32 {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (color[3].clamp(0.0, 1.0) as f32 * scale.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(byte(color[0]), byte(color[1]), byte(color[2]), a)
}

/// Where a box of `size` pixels sits when placed from the anchor's point of a frame, moved by
/// `offset` shares of the frame's height: its top left corner. The box leans on the anchor: a
/// left anchor puts its left edge there, a right anchor its right edge, the middle ones centre
/// it; the same from the top and bottom.
fn place(widget: &Widget, frame: Vec2, size: Vec2) -> Pos2 {
    let [ax, ay] = widget.anchor.point();
    let (ax, ay) = (ax as f32, ay as f32);
    let x = ax * frame.x + widget.offset[0] as f32 * frame.y;
    let y = ay * frame.y + widget.offset[1] as f32 * frame.y;
    Pos2::new(x - size.x * ax, y - size.y * ay)
}

/// One line of text laid out by egui at capital height `caps_px`: its galley, in the pack's
/// font when it gives one ([`crate::ui`]), noting the characters that font lacks.
fn galley(painter: &egui::Painter, text: &str, caps_px: f32, color: Color32) -> Arc<egui::Galley> {
    crate::inventory::galley_capped(painter, text, caps_px, color, MAX_CHARS)
}

/// Paints a galley with a dark outline under it so it reads on bright grass and on sky.
fn put_text(painter: &egui::Painter, at: Pos2, galley: &Arc<egui::Galley>, alpha: f32) {
    let outline = color32([0.0, 0.0, 0.0, 1.0], alpha * OUTLINE_ALPHA);
    for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let shadow = egui::epaint::TextShape::new(
            at + Vec2::new(dx, dy) * OUTLINE_PX,
            galley.clone(),
            outline,
        )
        .with_override_text_color(outline);
        painter.add(shadow);
    }
    painter.galley(at, galley.clone(), Color32::WHITE);
}

/// Shrinks `caps_px` so that a line `width_at(caps_px)` wide fits the frame.
fn fitted(caps_px: f32, frame_w: f32, width_at: &dyn Fn(f32) -> f32) -> f32 {
    let width = width_at(caps_px);
    if width > frame_w * MAX_WIDTH_SHARE && width > 0.0 {
        caps_px * frame_w * MAX_WIDTH_SHARE / width
    } else {
        caps_px
    }
}

/// Paints the widgets of `frame` (everything but the screen effects) on `painter`, over a
/// picture of `size` pixels, with the palette and the text size of `theme` (a colour that
/// names a role takes the palette's; every text is scaled). `image` gives the egui texture and
/// the pixel size of a pack image (the host loaded it before: [`images`]), `None` for one it
/// does not have; the sentences of what could not be drawn come back.
pub fn paint(
    painter: &egui::Painter,
    frame: &HudFrame,
    size: [f32; 2],
    image: &mut ImageLookup,
    theme: &Theme,
) -> Vec<String> {
    paint_some(painter, frame, size, image, theme, false)
}

/// [`paint`] over the hit markers alone ([`Kind::Marker`]): the signs of a hit a screen draws
/// that takes the HUD's place (the map screen), so a hit is seen while it is open.
pub fn paint_markers(
    painter: &egui::Painter,
    frame: &HudFrame,
    size: [f32; 2],
    image: &mut ImageLookup,
    theme: &Theme,
) -> Vec<String> {
    paint_some(painter, frame, size, image, theme, true)
}

/// Whether `frame` has hit markers that [`paint_markers`] draws.
pub fn has_markers(frame: &HudFrame) -> bool {
    frame.shown.iter().filter(|s| s.drawn).any(|s| {
        matches!(
            frame.profile.widgets.get(s.index).map(|w| &w.kind),
            Some(Kind::Marker { .. })
        )
    })
}

fn paint_some(
    painter: &egui::Painter,
    frame: &HudFrame,
    size: [f32; 2],
    image: &mut ImageLookup,
    theme: &Theme,
    markers_only: bool,
) -> Vec<String> {
    let mut problems = Vec::new();
    let frame_size = Vec2::new(size[0], size[1]);
    if !(size[0] > 0.0 && size[1] > 0.0 && size[0].is_finite() && size[1].is_finite()) {
        return problems;
    }
    let missing = |problems: &mut Vec<String>, path: &str| {
        problems.push(format!(
            "The HUD image `{path}` was not drawn: its file was not handed to the renderer."
        ));
    };
    for shown in frame.shown.iter().filter(|s| s.drawn) {
        let Some(widget) = frame.profile.widgets.get(shown.index) else {
            continue;
        };
        if markers_only && !matches!(widget.kind, Kind::Marker { .. }) {
            continue;
        }
        match &widget.kind {
            Kind::Text {
                color,
                role,
                backing,
                ..
            } => {
                let color = theme.color(*role, *color);
                if let Some(text) = &shown.text {
                    let caps = fitted(theme.scale(widget.size as f32) * size[1], size[0], &|c| {
                        galley(painter, text, c, Color32::WHITE).size().x
                    });
                    let g = galley(painter, text, caps, color32(color, 1.0));
                    let box_size = Vec2::new(g.size().x, caps);
                    let top_left = place(widget, frame_size, box_size);
                    // The galley's box is taller than the capitals: centre it on them.
                    let at = Pos2::new(top_left.x, top_left.y - (g.size().y - caps) * 0.5);
                    if let Some(back) = backing {
                        let pad = caps * BACKING_PAD;
                        painter.rect_filled(
                            Rect::from_min_size(top_left, box_size).expand(pad),
                            0.0,
                            color32(*back, 1.0),
                        );
                    }
                    put_text(painter, at, &g, color[3] as f32);
                }
            }
            Kind::Icon { color, role, .. } => {
                let color = theme.color(*role, *color);
                if let Some(path) = &shown.image {
                    match image(path) {
                        Some((id, [w, h])) if w > 0.0 && h > 0.0 => {
                            let side = widget.size as f32 * size[1];
                            let fit = side / w.max(h);
                            let box_size = Vec2::new(w * fit, h * fit);
                            let at = place(widget, frame_size, box_size);
                            painter.image(
                                id,
                                Rect::from_min_size(at, box_size),
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                color32(color, 1.0),
                            );
                        }
                        _ => missing(&mut problems, path),
                    }
                }
            }
            Kind::Bar {
                length,
                vertical,
                color,
                role,
                back_color,
                ..
            } => {
                let color = theme.color(*role, *color);
                let (long, thick) = (*length as f32 * size[1], widget.size as f32 * size[1]);
                let box_size = if *vertical {
                    Vec2::new(thick, long)
                } else {
                    Vec2::new(long, thick)
                };
                let at = place(widget, frame_size, box_size);
                let full = Rect::from_min_size(at, box_size);
                painter.rect_filled(full, 0.0, color32(*back_color, 1.0));
                let share = shown.strength.unwrap_or(0.0).clamp(0.0, 1.0) as f32;
                let fill = if *vertical {
                    Rect::from_min_max(
                        Pos2::new(full.min.x, full.max.y - box_size.y * share),
                        full.max,
                    )
                } else {
                    Rect::from_min_size(at, Vec2::new(box_size.x * share, box_size.y))
                };
                painter.rect_filled(fill, 0.0, color32(color, 1.0));
            }
            Kind::CompassTape {
                span_deg,
                length,
                labels,
                color,
                role,
            } => {
                if let Some(heading) = shown.value.as_f64() {
                    compass(
                        painter,
                        widget,
                        heading,
                        (*span_deg, *length as f32, *labels),
                        theme.color(*role, *color),
                        frame_size,
                        theme.ui_scale,
                    );
                }
            }
            Kind::Prompt {
                color,
                role,
                image: key_image,
                ..
            } => {
                let color = theme.color(*role, *color);
                if let Some(text) = &shown.text {
                    let frame_image = match key_image {
                        Some(path) => match image(path) {
                            Some(found) => Some(found),
                            None => {
                                missing(&mut problems, path);
                                None
                            }
                        },
                        None => None,
                    };
                    prompt(
                        painter,
                        widget,
                        (shown.key.as_deref().unwrap_or(""), text),
                        color,
                        frame_image,
                        frame_size,
                        theme.ui_scale,
                    );
                }
            }
            Kind::Marker { color, role, .. } => {
                marker(
                    painter,
                    widget,
                    shown,
                    theme.color(*role, *color),
                    frame_size,
                    image,
                    &mut problems,
                );
            }
            Kind::Arc { .. } | Kind::ScreenEffect { .. } => {}
            Kind::Notices {
                fade_s,
                color,
                role,
                backing,
                ..
            } => {
                // The lines, the newest first, stacked downward from the anchor; the block
                // leans on the anchor as any widget does, so a bottom anchor stacks them
                // upwards to it.
                let own = theme.color(*role, *color);
                let caps = theme.scale(widget.size as f32) * size[1];
                let advance = caps * NOTICE_LINE_OVER_CAPS;
                let block = Vec2::new(0.0, advance * shown.lines.len() as f32);
                let top = place(widget, frame_size, block);
                let max_w = size[0] * MAX_WIDTH_SHARE;
                for (row, line) in shown.lines.iter().enumerate() {
                    // A line with a role takes the role's colour under every palette (the
                    // default's too: a warning is orange whatever the pack's words are).
                    let mut ink = match line.role {
                        Some(role) => theme.palette.colors().role(role, own[3]),
                        None => own,
                    };
                    let alpha = if *fade_s > 0.0 {
                        (line.left_s / fade_s).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    ink[3] *= alpha;
                    let color = color32(ink, 1.0);
                    let whole = galley_capped(painter, &line.text, caps, color, MAX_SENTENCE_CHARS);
                    let g = if whole.size().x > max_w {
                        cut_capped(painter, &line.text, caps, color, max_w, MAX_SENTENCE_CHARS)
                    } else {
                        whole
                    };
                    let at = Pos2::new(
                        top.x - g.size().x * widget.anchor.point()[0] as f32,
                        top.y + row as f32 * advance,
                    );
                    if let Some(back) = backing {
                        painter.rect_filled(
                            Rect::from_min_size(at, Vec2::new(g.size().x, caps))
                                .expand(caps * BACKING_PAD),
                            0.0,
                            color32(*back, alpha as f32),
                        );
                    }
                    put_text(
                        painter,
                        Pos2::new(at.x, at.y - (g.size().y - caps) * 0.5),
                        &g,
                        ink[3] as f32,
                    );
                }
            }
        }
    }
    problems
}

/// The letter of a cardinal heading, `None` between them.
fn cardinal(deg: f64) -> Option<&'static str> {
    [(0.0, "N"), (90.0, "E"), (180.0, "S"), (270.0, "W")]
        .iter()
        .find_map(|(d, name)| ((deg - d).abs() < 1e-6).then_some(*name))
}

fn compass(
    painter: &egui::Painter,
    widget: &Widget,
    heading: f64,
    (span, length, labels): (f64, f32, bool),
    color: [f64; 4],
    frame: Vec2,
    ui_scale: f32,
) {
    if !heading.is_finite() || span <= 0.0 {
        return;
    }
    // The tape keeps the pack's own size; its labels grow with the text size.
    let (width, height) = (length * frame.y, widget.size as f32 * frame.y);
    let label_caps = height * 0.55 * ui_scale;
    let at = place(widget, frame, Vec2::new(width, height));
    let ink = color32(color, 1.0);
    let stroke = Stroke::new(1.5, ink);
    let centre = at.x + width * 0.5;
    let bottom = at.y + height;
    let heading = heading.rem_euclid(360.0);
    let first = ((heading - span * 0.5) / TICK_DEG).floor() * TICK_DEG;
    let steps = (span / TICK_DEG).ceil() as i64 + 2;
    for i in 0..steps {
        let deg = first + i as f64 * TICK_DEG;
        let x = centre + ((deg - heading) / span) as f32 * width;
        if x < at.x || x > at.x + width {
            continue;
        }
        let wrapped = deg.rem_euclid(360.0);
        let tall = if cardinal(wrapped).is_some() {
            0.7
        } else if (wrapped % MEDIUM_EVERY_DEG).abs() < 1e-6 {
            0.5
        } else {
            0.3
        };
        painter.line_segment(
            [Pos2::new(x, bottom), Pos2::new(x, bottom - height * tall)],
            stroke,
        );
        if labels && (wrapped % NUMBER_EVERY_DEG).abs() < 1e-6 {
            let text = cardinal(wrapped).map_or_else(|| format!("{wrapped:.0}"), str::to_string);
            let g = galley(painter, &text, label_caps, ink);
            put_text(
                painter,
                Pos2::new(x - g.size().x * 0.5, at.y - g.size().y * 0.5),
                &g,
                color[3] as f32,
            );
        }
    }
    painter.line_segment(
        [Pos2::new(at.x, bottom), Pos2::new(at.x + width, bottom)],
        Stroke::new(1.0, ink),
    );
    // The mark of the heading: a small triangle under the tape.
    let below = bottom + height * 0.25;
    let half = height * 0.2;
    let tip = Pos2::new(centre, bottom);
    let (l, r) = (
        Pos2::new(centre - half, below),
        Pos2::new(centre + half, below),
    );
    painter.line_segment([tip, l], stroke);
    painter.line_segment([tip, r], stroke);
    painter.line_segment([l, r], stroke);
}

fn prompt(
    painter: &egui::Painter,
    widget: &Widget,
    (key, text): (&str, &str),
    color: [f64; 4],
    frame_image: Option<(TextureId, [f32; 2])>,
    frame: Vec2,
    ui_scale: f32,
) {
    let ink = color32(color, 1.0);
    let measure = |caps: f32| {
        let key_w = if key.is_empty() {
            0.0
        } else {
            galley(painter, key, caps, ink)
                .size()
                .x
                .max(caps * KEY_FRAME)
                + caps * 0.5
        };
        let gap = if key.is_empty() { 0.0 } else { caps * KEY_GAP };
        (key_w, gap, galley(painter, text, caps, ink).size().x)
    };
    let caps = fitted(ui_scale * widget.size as f32 * frame.y, frame.x, &|c| {
        let (a, b, w) = measure(c);
        a + b + w
    });
    let (frame_w, gap, words_w) = measure(caps);
    let frame_h = caps * KEY_FRAME;
    let total = Vec2::new(frame_w + gap + words_w, frame_h.max(caps));
    let at = place(widget, frame, total);
    let pad = caps * BACKING_PAD;
    painter.rect_filled(
        Rect::from_min_size(at, total).expand(pad),
        0.0,
        color32([0.0, 0.0, 0.0, 0.45], 1.0),
    );
    let middle = at.y + total.y * 0.5;
    if !key.is_empty() {
        let key_box = Rect::from_min_size(
            Pos2::new(at.x, middle - frame_h * 0.5),
            Vec2::new(frame_w, frame_h),
        );
        match frame_image {
            Some((id, [iw, ih])) if iw > 0.0 && ih > 0.0 => {
                // The pack's image as the key's frame, as big as the widget's size makes it.
                let fit = (frame_h / ih).min(frame_w / iw);
                let img = Rect::from_center_size(key_box.center(), Vec2::new(iw * fit, ih * fit));
                painter.image(
                    id,
                    img,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            _ => {
                painter.rect_stroke(key_box, 0.0, Stroke::new(1.5, ink), StrokeKind::Inside);
            }
        }
        let g = galley(painter, key, caps, ink);
        let size = g.size();
        put_text(
            painter,
            Pos2::new(key_box.center().x - size.x * 0.5, middle - size.y * 0.5),
            &g,
            color[3] as f32,
        );
    }
    let g = galley(painter, text, caps, ink);
    let size = g.size();
    put_text(
        painter,
        Pos2::new(at.x + frame_w + gap, middle - size.y * 0.5),
        &g,
        color[3] as f32,
    );
}

fn marker(
    painter: &egui::Painter,
    widget: &Widget,
    shown: &Shown,
    color: [f64; 4],
    frame: Vec2,
    image: &mut ImageLookup,
    problems: &mut Vec<String>,
) {
    let strength = shown.strength.unwrap_or(0.0).clamp(0.0, 1.0) as f32;
    let side = widget.size as f32 * frame.y;
    let at = place(widget, frame, Vec2::splat(side));
    let boxed = Rect::from_min_size(at, Vec2::splat(side));
    if let Some(path) = &shown.image {
        match image(path) {
            Some((id, _)) => {
                painter.image(
                    id,
                    boxed,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    color32(color, strength),
                );
            }
            None => problems.push(format!(
                "The HUD image `{path}` was not drawn: its file was not handed to the renderer."
            )),
        }
        return;
    }
    let half = side * 0.5;
    let centre = boxed.center();
    let stroke = Stroke::new((side * 0.06).max(1.5), color32(color, strength));
    for (dx, dy) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
        painter.line_segment(
            [
                centre + Vec2::new(dx, dy) * half * MARKER_NEAR,
                centre + Vec2::new(dx, dy) * half * MARKER_FAR,
            ],
            stroke,
        );
    }
}

/// The edges of the frame in `color`, darkest at the very edge: nested strips, each a little
/// shallower than the one before, so the colour builds up towards the edge to `edge` there.
fn vignette(out: &mut Vec<Quad>, color: [f64; 4], edge: f64, frame: [f64; 2]) {
    let edge = edge.clamp(0.0, 0.999);
    if edge <= 0.0 {
        return;
    }
    let each = 1.0 - (1.0 - edge).ppowf(1.0 / f64::from(VIGNETTE_BANDS));
    let (w, h) = (frame[0], frame[1]);
    for k in 0..VIGNETTE_BANDS {
        let depth = h * VIGNETTE_DEPTH * f64::from(VIGNETTE_BANDS - k) / f64::from(VIGNETTE_BANDS);
        for strip in [
            [0.0, 0.0, w, depth],
            [0.0, h - depth, w, h],
            [0.0, depth, depth, h - depth],
            [w - depth, depth, w, h - depth],
        ] {
            rect(out, strip, color, each);
        }
    }
}

fn screen_effect(
    out: &mut Vec<Quad>,
    effect: Effect,
    color: [f64; 4],
    strength: f64,
    frame: [f64; 2],
) {
    let strength = strength.clamp(0.0, 1.0);
    let whole = [0.0, 0.0, frame[0], frame[1]];
    match effect {
        Effect::Veil | Effect::Flash => rect(out, whole, color, strength),
        Effect::Vignette => vignette(out, color, strength * color[3], frame),
        Effect::Desaturate => rect(out, whole, color, strength * DESATURATE_VEIL),
        Effect::Blur => {
            rect(out, whole, color, strength * BLUR_HAZE);
            vignette(out, color, strength * BLUR_EDGE * color[3], frame);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use gamecraft_project::hud::{Notice, ViewKind, evaluate};
    use serde_json::{Value, json};

    fn frame_of(widgets: Value, values: &[(&str, Value)]) -> HudFrame {
        frame_with(widgets, values, &[])
    }

    /// [`frame_of`] with the notices showing for the character, oldest first.
    fn frame_with(widgets: Value, values: &[(&str, Value)], notices: &[Notice]) -> HudFrame {
        let text = json!({"gamecraft_hud": 1, "id": "t", "widgets": widgets}).to_string();
        let profile = Arc::new(Profile::parse(&text, "t.json").unwrap());
        let map: std::collections::BTreeMap<String, Value> = values
            .iter()
            .map(|(k, v)| ((*k).into(), v.clone()))
            .collect();
        let lookup = move |n: &str| map.get(n).cloned().unwrap_or(Value::Null);
        let shown = evaluate(
            &profile,
            ViewKind::First,
            &lookup,
            &|_| Some("F".to_string()),
            &gamecraft_project::locale::CatalogTexts::default(),
            notices,
        );
        HudFrame { profile, shown }
    }

    /// Paints `frame` with egui on a picture of `size`, headless: the shapes it made.
    fn shapes(
        frame: &HudFrame,
        size: [f32; 2],
        have: &[&str],
    ) -> (Vec<egui::epaint::ClippedShape>, Vec<String>) {
        shapes_with(frame, size, have, &Theme::default())
    }

    /// [`shapes`] under a theme.
    fn shapes_with(
        frame: &HudFrame,
        size: [f32; 2],
        have: &[&str],
        theme: &Theme,
    ) -> (Vec<egui::epaint::ClippedShape>, Vec<String>) {
        let ctx = crate::ui::engine_context();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(size[0], size[1]))),
            ..Default::default()
        };
        let mut problems = Vec::new();
        let have: Vec<String> = have.iter().map(|s| (*s).to_string()).collect();
        let mut output = ctx.run_ui(input, |ui| {
            let painter = ui.painter().clone();
            problems = paint(
                &painter,
                frame,
                size,
                &mut |path| {
                    have.iter()
                        .any(|h| h == path)
                        .then_some((TextureId::Managed(1), [64.0, 32.0]))
                },
                theme,
            );
        });
        output.textures_delta.clear();
        (output.shapes, problems)
    }

    fn bounds(shapes: &[egui::epaint::ClippedShape]) -> Rect {
        shapes
            .iter()
            .map(|s| s.shape.visual_bounding_rect())
            .fold(Rect::NOTHING, |a, b| a.union(b))
    }

    #[test]
    fn text_leans_on_its_anchor_and_scales_with_the_frame_height() {
        let frame = frame_of(
            json!([{"kind": "text", "anchor": "bottom_right", "offset": [-0.04, -0.04],
                    "size": 0.05, "bind": "stance", "format": "{upper}"}]),
            &[("stance", json!("prone"))],
        );
        for size in [[1280.0, 720.0], [640.0, 360.0]] {
            let (shapes, problems) = shapes(&frame, size, &[]);
            assert!(problems.is_empty() && !shapes.is_empty());
            let b = bounds(&shapes);
            // The right edge 4 % of the height from the right edge, the bottom likewise (the
            // outline reaches a few pixels further; the font's box is taller than its capitals).
            let margin_x = size[0] - b.max.x;
            let margin_y = size[1] - b.max.y;
            assert!(
                (margin_x - 0.04 * size[1]).abs() < 0.02 * size[1],
                "{margin_x} at {size:?}"
            );
            assert!(
                (margin_y - 0.04 * size[1]).abs() < 0.04 * size[1],
                "{margin_y} at {size:?}"
            );
            // Capitals of 5 % of the height: the text is about that tall.
            assert!(
                b.height() > 0.04 * size[1] && b.height() < 0.12 * size[1],
                "{b:?}"
            );
        }
    }

    #[test]
    fn the_text_size_scales_the_words() {
        let frame = frame_of(
            json!([{"kind": "text", "anchor": "top_left", "size": 0.05, "bind": "stance",
                    "color": [1, 0, 0, 1], "role": "foe", "format": "{upper}"}]),
            &[("stance", json!("prone"))],
        );
        let size = [1280.0, 720.0];
        let (plain, _) = shapes(&frame, size, &[]);
        let (big, _) = shapes_with(&frame, size, &[], &Theme::new(Palette::Default, 2.0));
        let (small, _) = shapes_with(&frame, size, &[], &Theme::new(Palette::Default, 0.75));
        let ratio = |a: &Vec<egui::epaint::ClippedShape>, b: &Vec<egui::epaint::ClippedShape>| {
            bounds(a).height() / bounds(b).height()
        };
        assert!(
            (ratio(&big, &plain) - 2.0).abs() < 0.25,
            "{}",
            ratio(&big, &plain)
        );
        assert!(
            (ratio(&small, &plain) - 0.75).abs() < 0.15,
            "{}",
            ratio(&small, &plain)
        );
        // A widget that names a role takes the palette's colour for it; one that does not
        // keeps its own; under the default palette every colour is the pack's.
        let theme = Theme::new(Palette::Deuteranopia, 1.0);
        assert_eq!(
            theme.color(Some(Role::Foe), [1.0, 0.0, 0.0, 0.5]),
            [1.0, 1.0, 0.30, 0.5]
        );
        assert_eq!(
            theme.color(None, [1.0, 0.0, 0.0, 0.5]),
            [1.0, 0.0, 0.0, 0.5]
        );
        assert_eq!(
            Theme::default().color(Some(Role::Foe), [1.0, 0.0, 0.0, 0.5]),
            [1.0, 0.0, 0.0, 0.5]
        );
        assert_eq!(
            theme.chrome(Chrome::Text, [0.5, 0.5, 0.5, 1.0]),
            [0.5, 0.5, 0.5, 1.0]
        );
        assert_eq!(
            Theme::new(Palette::HighContrast, 1.0).chrome(Chrome::Text, [0.5, 0.5, 0.5, 1.0]),
            [1.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(Theme::new(Palette::Default, 3.0).ui_scale, 1.0);
        assert!((Theme::new(Palette::Default, 1.5).scale(0.05) - 0.075).abs() < 1e-6);
    }

    #[test]
    fn lower_case_and_punctuation_are_drawn_by_the_font() {
        let frame = frame_of(
            json!([{"kind": "text", "anchor": "top_left", "size": 0.04, "bind": "stance",
                    "format": "x / y {}"}]),
            &[("stance", json!("prone"))],
        );
        let (shapes, _) = shapes(&frame, [1280.0, 720.0], &[]);
        let drawn: String = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .next()
            .unwrap();
        assert_eq!(drawn, "x / y prone");
    }

    #[test]
    fn a_notices_widget_stacks_its_lines_newest_first_and_fades_the_one_going() {
        let notice = |text: &str, role: Option<Role>, left_s: f64| Notice {
            text: text.into(),
            text_key: None,
            role,
            left_s,
        };
        let notices = [
            notice("the oldest", None, 3.0),
            notice("a warning", Some(Role::Warning), 2.0),
            notice("going", None, 0.1),
        ];
        let frame = frame_with(
            json!([{"kind": "notices", "anchor": "top", "offset": [0, 0.1], "size": 0.026,
                    "lines": 2, "backing": [0, 0, 0, 0.5]}]),
            &[],
            &notices,
        );
        assert!(has_widgets(&frame));
        let (painted, problems) = shapes(&frame, [1280.0, 720.0], &[]);
        assert!(problems.is_empty(), "{problems:?}");
        // Two lines (the newest two), each a backing and a text with its outline.
        let rects: Vec<egui::epaint::RectShape> = painted
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) => Some(r.clone()),
                _ => None,
            })
            .collect();
        let texts: Vec<&egui::epaint::TextShape> = painted
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.override_text_color.is_none() => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!((rects.len(), texts.len()), (2, 2), "{painted:?}");
        // The newest on top, the second one line under it, each centred on the frame; the
        // block starts at the anchor (a tenth down), the first line's capitals on it.
        let caps = 720.0 * 0.026;
        let (first, second) = (&texts[0], &texts[1]);
        assert!(
            (second.pos.y - first.pos.y - caps * NOTICE_LINE_OVER_CAPS).abs() < 1.0,
            "{first:?} {second:?}"
        );
        assert!(
            (first.pos.x - (640.0 - first.galley.size().x * 0.5)).abs() < 1.5,
            "{first:?}"
        );
        assert!(
            (720.0 * 0.1 - caps * 0.4..=720.0 * 0.1 + 1.0).contains(&first.pos.y),
            "{first:?}"
        );
        // The one going fades: its backing is fainter, with the default fade of half a second.
        assert!(
            rects.iter().any(|r| r.fill.a() < 40) && rects.iter().any(|r| r.fill.a() > 120),
            "{rects:?}"
        );
        // None showing: nothing.
        let frame = frame_with(json!([{"kind": "notices"}]), &[], &[]);
        assert!(!has_widgets(&frame));
        assert!(shapes(&frame, [1280.0, 720.0], &[]).0.is_empty());
    }

    #[test]
    fn a_widget_that_is_not_drawn_makes_no_shapes() {
        let frame = frame_of(
            json!([{"kind": "text", "bind": "stance", "format": "x"}]),
            &[],
        );
        assert!(shapes(&frame, [1280.0, 720.0], &[]).0.is_empty());
        assert!(!has_widgets(&frame));
    }

    #[test]
    fn effects_make_quads_in_proportion_to_their_strength_and_bars_fill_by_share() {
        let frame = frame_of(
            json!([
                {"kind": "screen_effect", "effect": "veil", "bind": "health.bleeding",
                 "color": [0.5, 0, 0, 1]},
                {"kind": "screen_effect", "effect": "vignette", "bind": "health.bleeding"},
                {"kind": "bar", "anchor": "top_left", "bind": "health.share", "length": 0.4,
                 "size": 0.05}
            ]),
            &[
                ("health.bleeding", json!(0.5)),
                ("health.share", json!(0.25)),
            ],
        );
        let quads = effect_quads(&frame, [1000.0, 500.0], &Theme::default());
        // The veil: one quad at half its alpha; the vignette: bands of four strips.
        assert!((quads[0].alpha - 0.5).abs() < 1e-9);
        assert_eq!(quads.len(), 1 + 24 * 4);
        // The vignette adds up to the strength at the edge.
        let each = quads[1].alpha;
        let edge = 1.0 - (1.0 - each).powi(24);
        assert!((edge - 0.5).abs() < 1e-6, "{edge}");
        // The bar: a back and a fill a quarter long (of 0.4 of the height, 500 px).
        let (shapes, _) = shapes(&frame, [1000.0, 500.0], &[]);
        let rects: Vec<Rect> = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) => Some(r.rect),
                _ => None,
            })
            .collect();
        assert_eq!(rects.len(), 2);
        assert!((rects[0].width() - 200.0).abs() < 1e-3);
        assert!((rects[1].width() - 50.0).abs() < 1e-3, "{rects:?}");
    }

    #[test]
    fn an_icon_without_its_file_is_a_problem_and_a_present_one_is_fitted() {
        let frame = frame_of(
            json!([{"kind": "icon", "anchor": "bottom_left", "bind": "stance", "size": 0.1,
                    "images": {"stand": "ui/stand.png"}}]),
            &[("stance", json!("stand"))],
        );
        let (none, problems) = shapes(&frame, [800.0, 600.0], &[]);
        assert!(none.is_empty());
        assert!(problems[0].contains("ui/stand.png"), "{problems:?}");
        let (some, problems) = shapes(&frame, [800.0, 600.0], &["ui/stand.png"]);
        assert!(problems.is_empty());
        // Fitted in a square of 10 % of the height, the longer side along it.
        let b = bounds(&some);
        assert!(
            (b.width() - 60.0).abs() < 1e-3 && (b.height() - 30.0).abs() < 1e-3,
            "{b:?}"
        );
        assert_eq!(images(&frame), vec!["ui/stand.png".to_string()]);
    }

    #[test]
    fn a_prompt_draws_the_key_and_the_words_with_or_without_a_frame_image() {
        let widgets = |image: Option<&str>| {
            let mut w = json!({"kind": "prompt", "anchor": "center", "offset": [0, 0.06],
                "size": 0.04, "bind": "interact.prompt", "key_action": "interact"});
            if let Some(image) = image {
                w["image"] = json!(image);
            }
            json!([w])
        };
        let values = [("interact.prompt", json!("Search"))];
        let plain = frame_of(widgets(None), &values);
        let framed = frame_of(widgets(Some("ui/key.png")), &values);
        let texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
            shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect()
        };
        let (plain_shapes, _) = shapes(&plain, [1280.0, 720.0], &[]);
        let words = texts(&plain_shapes);
        assert!(words.contains(&"F".to_string()) && words.contains(&"Search".to_string()));
        // Centred under the middle of the frame.
        let b = bounds(&plain_shapes);
        assert!((b.center().x - 640.0).abs() < 30.0, "{b:?}");
        assert!(b.min.y > 360.0, "{b:?}");
        let (framed_shapes, problems) = shapes(&framed, [1280.0, 720.0], &["ui/key.png"]);
        assert!(problems.is_empty());
        assert!(
            framed_shapes
                .iter()
                .any(|s| matches!(s.shape, egui::Shape::Mesh(_)))
        );
        // A frame image that is missing is said, and the outline frame stands in.
        let (fallback, problems) = shapes(&framed, [1280.0, 720.0], &[]);
        assert!(problems[0].contains("ui/key.png"));
        assert!(!fallback.is_empty());
    }

    #[test]
    fn a_compass_tape_marks_the_heading_and_the_cardinals() {
        let frame = frame_of(
            json!([{"kind": "compass_tape", "anchor": "top", "size": 0.03, "length": 0.5,
                    "bind": "heading_deg", "span_deg": 120}]),
            &[("heading_deg", json!(0.0))],
        );
        let (shapes, _) = shapes(&frame, [1280.0, 720.0], &[]);
        let words: Vec<String> = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        assert!(words.contains(&"N".to_string()), "{words:?}");
        assert!(words.contains(&"30".to_string()) && words.contains(&"330".to_string()));
    }

    #[test]
    fn an_arc_is_drawn_as_dashes_in_the_world_fading_toward_its_end() {
        let frame = frame_of(
            json!([{"kind": "arc", "bind": "throw.arc", "size": 0.005,
                    "color": [1.0, 0.8, 0.2, 0.8]}]),
            &[(
                "throw.arc",
                json!([[0.0, 1.25, -1.0], [0.0, 1.5, -1.5], [0.0, 1.45, -2.0]]),
            )],
        );
        // Nothing is painted over the frame, and a frame with only an arc has no widgets.
        let (painted, problems) = shapes(&frame, [1280.0, 720.0], &[]);
        assert!(painted.is_empty() && problems.is_empty(), "{painted:?}");
        assert!(!has_widgets(&frame));
        let lines = arc_segments(&frame, &Theme::default(), 720);
        assert_eq!(lines.len(), 2, "one dash per step");
        assert_eq!(lines[0].from, [0.0, 1.25, -1.0]);
        assert_eq!(
            lines[0].to,
            [0.0, 1.25 + 0.25 * ARC_DOT_SHARE, -1.0 - 0.5 * ARC_DOT_SHARE]
        );
        assert_eq!(lines[1].from, [0.0, 1.5, -1.5]);
        // 0.005 of 720 pixels thick; the colour's bytes, the alpha falling to 0.65 times.
        assert_eq!(lines[0].width_px, 3.6);
        assert_eq!(lines[0].rgba, [255, 204, 51, 204]);
        assert_eq!(lines[1].rgba, [255, 204, 51, 133]);
        // Clamped to a readable thickness on a small picture.
        let thin = arc_segments(&frame, &Theme::default(), 100);
        assert_eq!(thin[0].width_px, ARC_PX.0);
        // Nothing while the binding reads null, and nothing from another kind of widget.
        let empty = frame_of(
            json!([{"kind": "arc", "bind": "throw.arc"}, {"kind": "text", "bind": "stance"}]),
            &[("stance", json!("stand"))],
        );
        assert!(arc_segments(&empty, &Theme::default(), 720).is_empty());
    }
}
