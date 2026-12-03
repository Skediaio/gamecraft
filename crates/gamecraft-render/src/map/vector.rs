//! Draw the sheet's pre-triangulated vector art at screen resolution.

use super::{Font, Screen, line, polyline};
use crate::held_view::{self, Quad, Sampling};
use crate::sprites::WHITE;
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_project::distance_m;
use gamecraft_project::map::{MAX_MAP_VECTOR_DASHES, VectorKind, VectorLayer, VectorOutline};
use std::collections::{BTreeMap, btree_map::Entry};

const MAX_MAP_SYMBOL_SIDE: u32 = 512;

pub(crate) fn check_symbol_dimensions(size: (u32, u32)) -> Result<(), String> {
    let (w, h) = size;
    if w == 0 || h == 0 || w.max(h) > MAX_MAP_SYMBOL_SIDE {
        return Err(format!(
            "each side must be 1–{MAX_MAP_SYMBOL_SIDE} pixels (got {w} × {h})"
        ));
    }
    Ok(())
}

pub(super) fn draw(
    vector: &VectorLayer,
    screen: &Screen<'_>,
    size_of: &mut dyn FnMut(&str) -> Option<(u32, u32)>,
    check_symbol: &mut dyn FnMut(&str) -> Result<(), String>,
    out: &mut Vec<Quad>,
    problems: &mut Vec<String>,
) {
    let uses_font = vector
        .features
        .iter()
        .any(|feature| matches!(feature.kind, VectorKind::Label { .. }));
    let font = screen
        .sheet
        .font
        .as_ref()
        .filter(|_| uses_font)
        .and_then(|font| {
            let Some(size) = size_of(&font.image) else {
                problems.push(format!(
                    "The map font image `{}` is not available.",
                    font.image
                ));
                return None;
            };
            let cells = font.chars.chars().count() as u32;
            if cells == 0 || size.0 == 0 || size.1 == 0 || !size.0.is_multiple_of(cells) {
                problems.push(format!(
                    "The map font image `{}` needs one equally wide pixel cell per character.",
                    font.image
                ));
                return None;
            }
            Some(Font { font, size })
        });
    let mut features: Vec<_> = vector.features.iter().enumerate().collect();
    features.sort_by_key(|(_, feature)| feature.layer);
    let mut symbols = BTreeMap::new();
    for (index, feature) in features {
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
                        let corners = [a, b, c, c].map(|point| screen.world_to_screen(point));
                        out.push(Quad::new(WHITE, corners, [[0.5; 2]; 4], 1.0).tinted(*fill));
                    }
                }
                if let Some(outline) = outline {
                    for ring in std::iter::once(outer).chain(holes.iter()) {
                        let points: Vec<_> = ring
                            .iter()
                            .chain(ring.first())
                            .map(|&point| screen.world_to_screen(point))
                            .collect();
                        out.extend(polyline(&points, outline.width_px, outline.color));
                    }
                }
            }
            VectorKind::Line {
                points,
                color,
                width_m,
                width_px,
                dash_m,
            } => {
                let width =
                    width_px.or_else(|| width_m.map(|width| width / screen.metres_per_px()));
                if let Some(width) = width
                    && width.is_finite()
                    && width > 0.0
                {
                    if let Some(dash) = dash_m {
                        dashed(points, *dash, width, *color, screen, out);
                    } else {
                        let points: Vec<_> = points
                            .iter()
                            .map(|&point| screen.world_to_screen(point))
                            .collect();
                        out.extend(polyline(&points, width, *color));
                    }
                }
            }
            VectorKind::Label {
                at,
                text,
                size_px,
                rotation_deg,
                color,
                halo,
                min_zoom,
                max_zoom,
            } => {
                if let Some(font) = font
                    && min_zoom.is_none_or(|zoom| screen.zoom() >= zoom)
                    && max_zoom.is_none_or(|zoom| screen.zoom() <= zoom)
                {
                    label(
                        font,
                        [screen.world_to_screen(*at), [*size_px, *rotation_deg]],
                        text,
                        *color,
                        halo.as_ref(),
                        out,
                    );
                }
            }
            VectorKind::Point { at, image, size_px } => {
                let [x, y] = screen.world_to_screen(*at);
                let half = *size_px * 0.5;
                let [screen_w, screen_h] = screen.size();
                if !x.is_finite()
                    || !y.is_finite()
                    || x < -half
                    || y < -half
                    || x > screen_w + half
                    || y > screen_h + half
                {
                    continue;
                }
                let dimensions = match symbols.entry(image.as_str()) {
                    Entry::Occupied(entry) => *entry.get(),
                    Entry::Vacant(entry) => {
                        let size = check_symbol(image).and_then(|()| {
                            let dimensions = size_of(image).ok_or("the image cannot be drawn")?;
                            check_symbol_dimensions(dimensions)?;
                            Ok(dimensions)
                        });
                        let size = match size {
                            Ok(size) => Some(size),
                            Err(problem) => {
                                problems.push(format!(
                                    "vector.features[{index}].image `{image}`: {problem}."
                                ));
                                None
                            }
                        };
                        *entry.insert(size)
                    }
                };
                let Some((w, h)) = dimensions else { continue };
                let ratio = *size_px / f64::from(w.max(h));
                let [hx, hy] = [f64::from(w), f64::from(h)].map(|side| side * ratio * 0.5);
                out.push(Quad::new(
                    image,
                    [
                        [x - hx, y - hy],
                        [x + hx, y - hy],
                        [x + hx, y + hy],
                        [x - hx, y + hy],
                    ],
                    [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                    1.0,
                ));
            }
        }
    }
}

/// Equal on/off distances measured on the world path, with phase shared across vertices.
fn dashed(
    points: &[[f64; 2]],
    dash: f64,
    width: f64,
    color: [f64; 4],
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
            if ink && let Some(quad) = line(at(start), at(end), width, color) {
                out.push(quad);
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

fn label(
    font: Font<'_>,
    [centre, [size_px, rotation_deg]]: [[f64; 2]; 2],
    text: &str,
    color: [f64; 4],
    halo: Option<&VectorOutline>,
    out: &mut Vec<Quad>,
) {
    // At least one source texel per screen pixel block. The unrotated top-left is snapped
    // to the pixel grid, and nearest sampling keeps atlas cells and tilted edges distinct.
    let cell_height = f64::from(font.size.1);
    let height = (size_px / cell_height).round().max(1.0) * cell_height;
    let width = held_view::text_width(font.font, font.size, text, height);
    let offset = [width * 0.5, height * 0.5];
    let centre = [
        (centre[0] - offset[0]).round() + offset[0],
        (centre[1] - offset[1]).round() + offset[1],
    ];
    let (sin, cos) = deg_to_rad(rotation_deg).psin_cos();
    let mut glyphs = held_view::text_quads(font.font, font.size, text, centre, height, 1.0);
    for glyph in &mut glyphs {
        glyph.sampling = Sampling::Nearest;
        glyph.tint = color;
        glyph.corners = glyph.corners.map(|[x, y]| {
            let [x, y] = [x - centre[0], y - centre[1]];
            [centre[0] + x * cos - y * sin, centre[1] + x * sin + y * cos]
        });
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
