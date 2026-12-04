//! Debug geometry and camera-facing text, through VisionCraft's two overlay line queues.

use crate::effects::Segment;
use egui::epaint::text::{Fonts, Galley, TextOptions, ViewportKey};
use egui::{Color32, ColorImage, FontDefinitions, FontId};
use gamecraft_math::{Orientation, Portable};
use gamecraft_world::debug_draw::{Geometry, Shape};
use glam::{DVec3, Mat4, Vec4};
use std::collections::BTreeMap;
use std::sync::Arc;

const LINE_PX: f32 = 3.0;
const FONT_PX: f32 = 16.0;
const SPHERE_STEPS: u32 = 24;

#[derive(Default)]
pub(crate) struct DebugDraw {
    shapes: Arc<[Shape]>,
    tested: Vec<Segment>,
    on_top: Vec<Segment>,
    labels: BTreeMap<String, Vec<Span>>,
    fonts: Option<Fonts>,
}

struct Span {
    x0: f32,
    x1: f32,
    y: f32,
}

impl DebugDraw {
    pub(crate) fn set(&mut self, shapes: Arc<[Shape]>) {
        if Arc::ptr_eq(&self.shapes, &shapes) {
            return;
        }
        self.tested.clear();
        self.on_top.clear();
        self.labels.retain(|text, _| {
            shapes.iter().any(|shape| matches!(&shape.geometry, Geometry::Text { text: active, .. } if active == text))
        });
        let mut missing = BTreeMap::new();
        for shape in shapes.iter() {
            if let Geometry::Text { text, .. } = &shape.geometry {
                if !self.labels.contains_key(text) {
                    missing.insert(text, None);
                }
                continue;
            }
            let target = if shape.depth_test {
                &mut self.tested
            } else {
                &mut self.on_top
            };
            let rgba = rgba(shape);
            outline(&shape.geometry, |from, to| {
                target.push(Segment {
                    from: from.to_array(),
                    to: to.to_array(),
                    rgba,
                    width_px: LINE_PX,
                })
            });
        }
        if !missing.is_empty() {
            let options = TextOptions::default();
            let fonts = self
                .fonts
                .get_or_insert_with(|| Fonts::new(options, FontDefinitions::default()));
            fonts.begin_pass(options, ViewportKey::default());
            let mut view = fonts.with_pixels_per_point(1.0);
            for (text, galley) in &mut missing {
                *galley = Some(view.layout_no_wrap(
                    (*text).clone(),
                    FontId::proportional(FONT_PX),
                    Color32::WHITE,
                ));
            }
            let atlas = view.image();
            for (text, galley) in missing {
                if let Some(galley) = galley {
                    self.labels
                        .insert(text.clone(), raster_spans(&galley, &atlas));
                }
            }
        }
        self.shapes = shapes;
    }

    pub(crate) fn frame(
        &self,
        view: Mat4,
        proj: Mat4,
        [width, height]: [u32; 2],
    ) -> (Vec<Segment>, Vec<Segment>) {
        let mut tested = self.tested.clone();
        let mut on_top = self.on_top.clone();
        if self.labels.is_empty() {
            return (tested, on_top);
        }
        let view_proj = proj * view;
        // The camera is rigid. Rows of its view matrix give world-space screen axes.
        let right = view.row(0).truncate().as_dvec3();
        let up = view.row(1).truncate().as_dvec3();
        let px_x = 2.0 / (f64::from(proj.x_axis.x) * f64::from(width.max(1)));
        let px_y = 2.0 / (f64::from(proj.y_axis.y) * f64::from(height.max(1)));
        for shape in self.shapes.iter() {
            let Geometry::Text { position, text } = &shape.geometry else {
                continue;
            };
            let Some(spans) = self.labels.get(text) else {
                continue;
            };
            let [x, y, z] = position.map(|value| value as f32);
            let clip = view_proj * Vec4::new(x, y, z, 1.0);
            if !clip.is_finite() || clip.w <= 0.0 || !(0.0..=clip.w).contains(&clip.z) {
                continue;
            }
            let position = DVec3::from_array(*position);
            let scale = f64::from(clip.w);
            let offset = |dx: f32, dy: f32| {
                (position + scale * (right * (f64::from(dx) * px_x) - up * (f64::from(dy) * px_y)))
                    .to_array()
            };
            let target = if shape.depth_test {
                &mut tested
            } else {
                &mut on_top
            };
            let rgba = rgba(shape);
            for span in spans {
                target.push(Segment {
                    from: offset(span.x0, span.y),
                    to: offset(span.x1, span.y),
                    rgba,
                    width_px: 1.0,
                });
            }
        }
        (tested, on_top)
    }
}

fn rgba(shape: &Shape) -> [u8; 4] {
    shape.color.map(|value| (value * 255.0).round() as u8)
}

fn outline(geometry: &Geometry, mut segment: impl FnMut(DVec3, DVec3)) {
    let v = DVec3::from_array;
    match geometry {
        Geometry::Line { from, to } => segment(v(*from), v(*to)),
        Geometry::Polyline { points } => {
            for pair in points.windows(2) {
                if let [a, b] = pair {
                    segment(v(*a), v(*b));
                }
            }
        }
        Geometry::Arrow { from, to } => {
            let (from, to) = (v(*from), v(*to));
            segment(from, to);
            let delta = to - from;
            if let Some(dir) = delta.try_normalize() {
                let (side, up) = dir.any_orthonormal_pair();
                let depth = delta.length() * 0.2;
                let base = to - dir * depth;
                for axis in [side, -side, up, -up] {
                    segment(base + axis * (depth * 0.45), to);
                }
            }
        }
        Geometry::Box {
            center,
            half_sizes,
            yaw_deg,
            pitch_deg,
            roll_deg,
        } => {
            let center = v(*center);
            let half = v(*half_sizes);
            let rotation = Orientation {
                yaw_deg: yaw_deg % 360.0,
                pitch_deg: pitch_deg % 360.0,
                roll_deg: roll_deg % 360.0,
            }
            .quaternion();
            for (axis, side, up) in [
                (DVec3::X, DVec3::Y, DVec3::Z),
                (DVec3::Y, DVec3::Z, DVec3::X),
                (DVec3::Z, DVec3::X, DVec3::Y),
            ] {
                for i in [-1.0, 1.0] {
                    for j in [-1.0, 1.0] {
                        let corner = (side * i + up * j) * half;
                        let axis = axis * half;
                        segment(
                            center + rotation * (corner - axis),
                            center + rotation * (corner + axis),
                        );
                    }
                }
            }
        }
        Geometry::Sphere { center, radius } => {
            let center = v(*center);
            for (u, w) in [
                (DVec3::X, DVec3::Y),
                (DVec3::Y, DVec3::Z),
                (DVec3::Z, DVec3::X),
            ] {
                let mut last = center + u * *radius;
                for index in 1..=SPHERE_STEPS {
                    let angle =
                        f64::from(index) * (std::f64::consts::TAU / f64::from(SPHERE_STEPS));
                    let (sin, cos) = angle.psin_cos();
                    let next = center + (u * cos + w * sin) * *radius;
                    segment(last, next);
                    last = next;
                }
            }
        }
        Geometry::Text { .. } => {}
    }
}

/// Rasterize through egui's font atlas. Horizontal coverage runs become one-pixel
/// segments so the scene can depth-test the letters using the same pass as the shapes.
fn raster_spans(galley: &Galley, atlas: &ColorImage) -> Vec<Span> {
    let mut spans = Vec::new();
    let [width, _] = atlas.resolution();
    for row in &galley.rows {
        for glyph in &row.glyphs {
            let uv = glyph.uv_rect;
            let [left, top] = uv.min.map(usize::from);
            let [right, bottom] = uv.max.map(usize::from);
            let origin = row.pos + glyph.pos.to_vec2() + uv.offset;
            let x = origin.x - galley.size().x * 0.5;
            let y = origin.y - galley.size().y;
            for ty in top..bottom {
                let mut cursor = left;
                while cursor < right {
                    let start = cursor;
                    while cursor < right && covered(atlas, ty * width + cursor) {
                        cursor += 1;
                    }
                    if cursor > start {
                        spans.push(Span {
                            x0: x + (start - left) as f32 + 0.5,
                            x1: x + (cursor - left) as f32 - 0.5,
                            y: y + (ty - top) as f32 + 0.5,
                        });
                    }
                    cursor += 1;
                }
            }
        }
    }
    spans
}

fn covered(atlas: &ColorImage, index: usize) -> bool {
    atlas
        .pixels()
        .get(index)
        .is_some_and(|pixel| pixel.a() >= 128)
}
