//! The quads of the sheet's pre-triangulated vector art at screen resolution, a feature at a
//! time ([`super::kept`] keeps them and puts them on the picture).

use super::kept::Images;
use super::{Font, Screen};
use crate::held_view::{self, Quad, Sampling};
use crate::sprites::{DISC, FEATHER, LINE, TENT, WHITE};
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_project::map::{
    MAX_MAP_VECTOR_DASHES, VectorCaps, VectorFeature, VectorKind, VectorOutline,
};
use gamecraft_project::{MapSheet, distance_m};

const MAX_MAP_SYMBOL_SIDE: u32 = 512;
/// The width up to which a stroke is the renderer's line profile, twice the width wide.
const PROFILE_STROKE_PX: f64 = 2.0;

pub(crate) fn check_symbol_dimensions(size: (u32, u32)) -> Result<(), String> {
    let (w, h) = size;
    if w == 0 || h == 0 || w.max(h) > MAX_MAP_SYMBOL_SIDE {
        return Err(format!(
            "each side must be 1–{MAX_MAP_SYMBOL_SIDE} pixels (got {w} × {h})"
        ));
    }
    Ok(())
}

/// The pixels of the font the labels of `sheet` are written in, `None` when nothing is written
/// in it, or why it cannot be.
pub(super) fn font_size(
    sheet: &MapSheet,
    size_of: &mut dyn FnMut(&str) -> Option<(u32, u32)>,
) -> Result<Option<(u32, u32)>, String> {
    let uses_font = sheet.vector_layer().is_some_and(|layer| {
        layer
            .features
            .iter()
            .any(|feature| matches!(feature.kind, VectorKind::Label { .. }))
    });
    let Some(font) = sheet.font.as_ref().filter(|_| uses_font) else {
        return Ok(None);
    };
    let Some(size) = size_of(&font.image) else {
        return Err(format!(
            "The map font image `{}` is not available.",
            font.image
        ));
    };
    let cells = font.chars.chars().count() as u32;
    if cells == 0 || size.0 == 0 || size.1 == 0 || !size.0.is_multiple_of(cells) {
        return Err(format!(
            "The map font image `{}` needs one equally wide pixel cell per character.",
            font.image
        ));
    }
    Ok(Some(size))
}

/// The pixels of a point's symbol, or why it is not drawn.
pub(super) fn symbol_size(image: &str, images: &mut Images<'_>) -> Result<(u32, u32), String> {
    (images.check_symbol)(image)?;
    let size = (images.size_of)(image).ok_or("the image cannot be drawn")?;
    check_symbol_dimensions(size)?;
    Ok(size)
}

/// The box round a feature's points on the sheet's image, pixels: least and greatest. A point
/// that is not a number makes it all there is.
pub(super) fn bounds(feature: &VectorFeature, sheet: &MapSheet) -> [[f64; 2]; 2] {
    let points = match &feature.kind {
        VectorKind::Area { outer, .. } => outer.as_slice(),
        VectorKind::Line { points, .. } => points.as_slice(),
        VectorKind::Label { at, .. } | VectorKind::Point { at, .. } => std::slice::from_ref(at),
    };
    let mut bounds = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
    for point in points {
        let at = sheet.world_to_image(point[0], point[1]);
        if !(at[0].is_finite() && at[1].is_finite()) {
            return [[f64::NEG_INFINITY; 2], [f64::INFINITY; 2]];
        }
        let [low, high] = &mut bounds;
        for ((low, high), at) in low.iter_mut().zip(high).zip(at) {
            *low = low.min(at);
            *high = high.max(at);
        }
    }
    bounds
}

/// How far a feature's ink reaches beyond its points at the zoom of `paper`, pixels.
pub(super) fn reach_px(feature: &VectorFeature, paper: &Screen<'_>, font: Option<Font<'_>>) -> f64 {
    // A stroke reaches half its width, or a pixel and a half when it is a thin one, and its
    // soft edge half a pixel more.
    let of_stroke = |width: f64| width * 0.5 + 2.0;
    match &feature.kind {
        VectorKind::Area { outline, .. } => outline
            .as_ref()
            .map_or(0.0, |outline| of_stroke(outline.width_px)),
        VectorKind::Line {
            width_m, width_px, ..
        } => of_stroke(line_width(*width_m, *width_px, paper).unwrap_or(0.0)),
        VectorKind::Label {
            text,
            size_px,
            halo,
            ..
        } => font.map_or(0.0, |font| {
            let [width, height] = label_box(font, text, *size_px);
            // Turned any way, moved to the pixel grid, and its halo round it.
            width.phypot(height) * 0.5 + 1.0 + halo.as_ref().map_or(0.0, |halo| halo.width_px)
        }),
        VectorKind::Point { size_px, .. } => *size_px * 0.5,
    }
}

/// Where on `screen` the point lies that a feature's quads ([`quads`]) are laid about: the
/// paper's corner, or a label's or a symbol's own place.
pub(super) fn anchor(
    feature: &VectorFeature,
    screen: &Screen<'_>,
    font: Option<Font<'_>>,
) -> [f64; 2] {
    match &feature.kind {
        VectorKind::Area { .. } | VectorKind::Line { .. } => screen.to_screen([0.0; 2]),
        VectorKind::Point { at, .. } => screen.world_to_screen(*at),
        VectorKind::Label {
            at, text, size_px, ..
        } => {
            let centre = screen.world_to_screen(*at);
            let Some(font) = font else { return centre };
            // The unrotated top left is snapped to the pixel grid.
            let [width, height] = label_box(font, text, *size_px);
            let offset = [width * 0.5, height * 0.5];
            [
                (centre[0] - offset[0]).round() + offset[0],
                (centre[1] - offset[1]).round() + offset[1],
            ]
        }
    }
}

/// The width of a line at the zoom of `paper`, pixels.
fn line_width(width_m: Option<f64>, width_px: Option<f64>, paper: &Screen<'_>) -> Option<f64> {
    width_px.or_else(|| width_m.map(|width| width / paper.metres_per_px()))
}

/// The quads of a feature on `paper`, about its [`anchor`]. `symbol` is the size of a point's
/// image.
pub(super) fn quads(
    feature: &VectorFeature,
    paper: &Screen<'_>,
    font: Option<Font<'_>>,
    symbol: Option<(u32, u32)>,
) -> Vec<Quad> {
    let mut out = Vec::new();
    match &feature.kind {
        VectorKind::Area {
            outer,
            holes,
            fill,
            outline,
            triangles,
        } => {
            if fill[3] > 0.0 {
                for &[a, b, c] in triangles {
                    let corners = [a, b, c, c].map(|point| paper.world_to_screen(point));
                    out.push(Quad::new(WHITE, corners, [[0.5; 2]; 4], 1.0).tinted(*fill));
                }
            }
            if let Some(outline) = outline {
                for ring in std::iter::once(outer).chain(holes.iter()) {
                    let points: Vec<_> = ring
                        .iter()
                        .map(|&point| paper.world_to_screen(point))
                        .collect();
                    stroke(
                        &points,
                        outline.width_px,
                        outline.color,
                        false,
                        true,
                        &mut out,
                    );
                }
            }
        }
        VectorKind::Line {
            points,
            color,
            width_m,
            width_px,
            dash_m,
            caps,
        } => {
            if let Some(width) = line_width(*width_m, *width_px, paper)
                && width.is_finite()
                && width > 0.0
            {
                let round_caps = *caps == Some(VectorCaps::Round);
                if let Some(dash) = dash_m {
                    dashed(points, *dash, width, *color, round_caps, paper, &mut out);
                } else {
                    let points: Vec<_> = points
                        .iter()
                        .map(|&point| paper.world_to_screen(point))
                        .collect();
                    stroke(&points, width, *color, round_caps, false, &mut out);
                }
            }
        }
        VectorKind::Label {
            text,
            size_px,
            rotation_deg,
            color,
            halo,
            min_zoom,
            max_zoom,
            ..
        } => {
            if let Some(font) = font
                && min_zoom.is_none_or(|zoom| paper.zoom() >= zoom)
                && max_zoom.is_none_or(|zoom| paper.zoom() <= zoom)
            {
                label(
                    font,
                    [*size_px, *rotation_deg],
                    text,
                    *color,
                    halo.as_ref(),
                    &mut out,
                );
            }
        }
        VectorKind::Point { image, size_px, .. } => {
            if let Some((w, h)) = symbol {
                let ratio = *size_px / f64::from(w.max(h));
                let [hx, hy] = [f64::from(w), f64::from(h)].map(|side| side * ratio * 0.5);
                out.push(Quad::new(
                    image,
                    [[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]],
                    [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                    1.0,
                ));
            }
        }
    }
    out
}

/// A stroke through `points` (pixels), `width` pixels wide, in `tint`: a line of the vector
/// layer, drawn with exactly its ink and an edge soft over one pixel at most, so that a
/// building's one-pixel outline is one pixel wide at every zoom ([`segment`]). Every vertex
/// gets a round join ([`disc`]); a stroke that is not `closed` and has `round_caps` ends in
/// round caps, otherwise flat at its end points. Nothing for a width or a point that is not
/// a (finite, positive) number.
fn stroke(
    points: &[[f64; 2]],
    width: f64,
    tint: [f64; 4],
    round_caps: bool,
    closed: bool,
    out: &mut Vec<Quad>,
) {
    if !(width.is_finite() && width > 0.0) || points.len() < 2 {
        return;
    }
    for pair in points.windows(2) {
        let [a, b] = pair else { continue };
        segment(*a, *b, width, tint, out);
    }
    if let (true, Some(first), Some(last)) = (closed, points.first(), points.last()) {
        segment(*last, *first, width, tint, out);
    }
    for (index, point) in points.iter().enumerate() {
        let end = !closed && (index == 0 || index == points.len() - 1);
        if !end || round_caps {
            disc(*point, width, tint, out);
        }
    }
}

/// One segment `a` to `b` of a stroke of `width` pixels, without joins or caps.
fn segment(a: [f64; 2], b: [f64; 2], width: f64, tint: [f64; 4], out: &mut Vec<Quad>) {
    let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    let len = dx.phypot(dy);
    if !(len.is_finite() && len > 0.0) || !(a[0].is_finite() && a[1].is_finite()) {
        return;
    }
    let [nx, ny] = [-dy / len, dx / len];
    let at = |p: [f64; 2], across: f64| [p[0] + nx * across, p[1] + ny * across];
    let rgb = [tint[0], tint[1], tint[2], 1.0];
    if width < 1.0 {
        // Narrower than a pixel: a tent three pixels wide at the width's opacity, so that the
        // ink is the width's wherever the stroke falls between pixels.
        out.push(
            Quad::new(
                TENT,
                [at(a, 1.5), at(b, 1.5), at(b, -1.5), at(a, -1.5)],
                [[0.5, 0.0], [0.5, 0.0], [0.5, 1.0], [0.5, 1.0]],
                tint[3] * width,
            )
            .tinted(rgb),
        );
    } else if width <= PROFILE_STROKE_PX {
        // The renderer's line profile, twice the width wide: its core is the stroke and its
        // soft edges take nothing from it.
        out.push(
            Quad::new(
                LINE,
                [at(a, width), at(b, width), at(b, -width), at(a, -width)],
                [[0.5, 0.0], [0.5, 0.0], [0.5, 1.0], [0.5, 1.0]],
                tint[3],
            )
            .tinted(rgb),
        );
    } else {
        // A flat core a pixel narrower than the stroke, and on either side a feather two
        // pixels tall, from half a pixel inside the core to half a pixel beyond the stroke's
        // edge, so that its ramp of one pixel is centred on the edge: the coverage a pixel has
        // of a hard edge.
        let core = width * 0.5 - 0.5;
        out.push(
            Quad::new(
                WHITE,
                [at(a, core), at(b, core), at(b, -core), at(a, -core)],
                [[0.5; 2]; 4],
                tint[3],
            )
            .tinted(rgb),
        );
        for side in [1.0, -1.0] {
            let (outer, inner) = (side * (core + 1.5), side * (core - 0.5));
            out.push(
                Quad::new(
                    FEATHER,
                    [at(a, outer), at(b, outer), at(b, inner), at(a, inner)],
                    [[0.5, 0.0], [0.5, 0.0], [0.5, 1.0], [0.5, 1.0]],
                    tint[3],
                )
                .tinted(rgb),
            );
        }
    }
}

/// A disc of the stroke's `width` at `at` (pixels): a join or a round cap.
fn disc(at: [f64; 2], width: f64, tint: [f64; 4], out: &mut Vec<Quad>) {
    if !(at[0].is_finite() && at[1].is_finite()) {
        return;
    }
    let half = width.max(1.0) * 0.5;
    out.push(
        Quad::new(
            DISC,
            [
                [at[0] - half, at[1] - half],
                [at[0] + half, at[1] - half],
                [at[0] + half, at[1] + half],
                [at[0] - half, at[1] + half],
            ],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            tint[3] * width.clamp(0.0, 1.0),
        )
        .tinted([tint[0], tint[1], tint[2], 1.0]),
    );
}

/// Equal on/off distances measured on the world path, with phase shared across vertices.
fn dashed(
    points: &[[f64; 2]],
    dash: f64,
    width: f64,
    color: [f64; 4],
    round_caps: bool,
    screen: &Screen<'_>,
    out: &mut Vec<Quad>,
) {
    let mut ink = true;
    let mut remaining = dash;
    let mut steps = 0;
    for pair in points.windows(2) {
        let [a, b] = pair else { continue };
        let length = distance_m(*a, *b);
        let at = |distance: f64| {
            let ratio = distance / length;
            screen.world_to_screen([a[0] + (b[0] - a[0]) * ratio, a[1] + (b[1] - a[1]) * ratio])
        };
        let mut start = 0.0;
        while start < length {
            if steps >= MAX_MAP_VECTOR_DASHES {
                return;
            }
            steps += 1;
            let used = remaining.min(length - start);
            let end = start + used;
            if end <= start {
                return;
            }
            if ink {
                segment(at(start), at(end), width, color, out);
                if round_caps {
                    for point in [at(start), at(end)] {
                        disc(point, width, color, out);
                    }
                }
            }
            remaining -= used;
            if remaining <= 0.0 {
                remaining = dash;
                ink = !ink;
            }
            start = end;
        }
    }
}

/// How wide and tall a label is, pixels: at least one source texel per screen pixel block.
fn label_box(font: Font<'_>, text: &str, size_px: f64) -> [f64; 2] {
    let cell_height = f64::from(font.size.1);
    let height = (size_px / cell_height).round().max(1.0) * cell_height;
    [
        held_view::text_width(font.font, font.size, text, height),
        height,
    ]
}

/// A label about its middle. Nearest sampling keeps atlas cells and tilted edges distinct.
fn label(
    font: Font<'_>,
    [size_px, rotation_deg]: [f64; 2],
    text: &str,
    color: [f64; 4],
    halo: Option<&VectorOutline>,
    out: &mut Vec<Quad>,
) {
    let [_, height] = label_box(font, text, size_px);
    let (sin, cos) = deg_to_rad(rotation_deg).psin_cos();
    let mut glyphs = held_view::text_quads(font.font, font.size, text, [0.0; 2], height, 1.0);
    for glyph in &mut glyphs {
        glyph.sampling = Sampling::Nearest;
        glyph.tint = color;
        glyph.corners = glyph
            .corners
            .map(|[x, y]| [x * cos - y * sin, x * sin + y * cos]);
    }
    if let Some(halo) = halo {
        // A small screen-space dilation of the glyph mask.
        for [dx, dy] in halo.halo_offsets() {
            out.extend(glyphs.iter().map(|glyph| {
                let mut stamp = glyph.clone().tinted(halo.color);
                stamp.corners = stamp.corners.map(|[x, y]| [x + dx, y + dy]);
                stamp
            }));
        }
    }
    out.extend(glyphs);
}
