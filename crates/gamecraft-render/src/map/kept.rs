//! The paper of a map: the sheet with its features and its grid, worked out once for a zoom
//! and kept ([`Kept`]). A feature becomes quads the first time it comes into view at a zoom, on
//! a paper whose corner is the origin; a frame puts them where the view has the paper. So a pan
//! moves what is there and builds what comes into view, and what lies outside the picture is
//! not in the frame.

use super::{
    BACKGROUND, Font, MapFrame, Screen, VECTOR_PAPER, clip_grid_quads, grid, max_grid_lines,
    sheet_size, vector,
};
use crate::held_view::Quad;
use crate::sprites::WHITE;
use gamecraft_project::MapSheet;
use gamecraft_project::map::{VectorFeature, VectorKind};
use std::collections::BTreeMap;
use std::sync::Arc;

/// What a map asks of whoever draws it: the images its quads show.
pub(crate) struct Images<'a> {
    /// An image's pixels, or `None` when it was not handed over.
    pub(crate) size_of: &'a mut dyn FnMut(&str) -> Option<(u32, u32)>,
    /// Whether a symbol may be drawn, from its header alone.
    pub(crate) check_symbol: &'a mut dyn FnMut(&str) -> Result<(), String>,
    /// Whether an image of the sheet can be drawn now: one that is still on its way is the
    /// paper's colour.
    pub(crate) there: &'a dyn Fn(&str) -> bool,
}

/// The quads of a frame, one after the other, with the corners where they fall.
pub(crate) type Lay<'a> = dyn FnMut(&Quad, [[f64; 2]; 4]) + 'a;

/// What is kept of a sheet: its features' bounds, and at one zoom the quads worked out so far.
#[derive(Default)]
pub(crate) struct Kept {
    sheet: Option<Arc<MapSheet>>,
    pixels: Option<(u32, u32)>,
    zoom: f64,
    /// The features in the order they are drawn.
    features: Vec<Feature>,
    /// The size of the sheet's font when labels are written in it, and why they cannot be.
    font: Option<(u32, u32)>,
    font_problem: Option<String>,
    /// The symbols met so far: their size, or why they are not drawn.
    symbols: BTreeMap<String, Result<(u32, u32), String>>,
    grid: Option<Vec<Quad>>,
    /// The triangles of the sheet's body, image pixels.
    body: Option<Vec<[[f64; 2]; 3]>>,
    /// Quads worked out since it was made.
    built: u64,
}

/// A feature of the sheet.
struct Feature {
    /// Its place in the sheet's file.
    index: usize,
    /// The box round its points, image pixels: least and greatest.
    bounds: [[f64; 2]; 2],
    /// Its quads at the zoom kept, once it came into view.
    quads: Option<Vec<Quad>>,
}

impl Kept {
    /// Quads worked out since it was made.
    pub(crate) fn built(&self) -> u64 {
        self.built
    }

    /// The screen of the paper of `frame` as it was laid last ([`Self::paper`]); `None` when
    /// nothing was, for want of a sheet.
    pub(crate) fn screen<'f>(&self, frame: &'f MapFrame, size: [f64; 2]) -> Option<Screen<'f>> {
        self.sheet.as_ref()?;
        Some(Screen::new(&frame.sheet, frame.view, size, self.pixels))
    }

    /// The triangles of the sheet's body as they fall on `screen`.
    pub(crate) fn body_on(&self, screen: &Screen<'_>) -> Option<Vec<[[f64; 2]; 3]>> {
        self.body.as_ref().map(|triangles| {
            triangles
                .iter()
                .map(|triangle| triangle.map(|point| screen.to_screen(point)))
                .collect()
        })
    }

    /// Forgets everything: an image it asked for is another one now.
    pub(crate) fn clear(&mut self) {
        *self = Kept {
            built: self.built,
            ..Kept::default()
        };
    }

    /// Lays the table, the sheet, its features and its grid on a picture, and says what of
    /// them cannot be drawn. The screen the rest of the map is laid on, or `None` when there is
    /// no sheet to lay anything on.
    pub(crate) fn paper<'f>(
        &mut self,
        frame: &'f MapFrame,
        size: [f64; 2],
        images: &mut Images<'_>,
        problems: &mut Vec<String>,
        lay: &mut Lay<'_>,
    ) -> Option<Screen<'f>> {
        // The table under the paper.
        self.lay_plain([[0.0, 0.0], size], BACKGROUND, lay);
        let sheet = frame.sheet.as_ref();
        let (pixels, tiles) = if let Some(image) = &sheet.image {
            match image.layout(images.size_of) {
                Ok(layout) => (Some(layout.pixels), layout.tiles),
                Err(problem) => {
                    problems.push(format!(
                        "The sheet `{}` is not drawn: {problem}.",
                        sheet.name
                    ));
                    self.clear();
                    return None;
                }
            }
        } else {
            (None, Vec::new())
        };
        let Some([iw, ih]) = sheet_size(sheet, pixels) else {
            problems.push(format!(
                "The sheet `{}` has no available image or vector layer.",
                sheet.name
            ));
            self.clear();
            return None;
        };
        let screen = Screen::new(sheet, frame.view, size, pixels);
        if sheet.image.is_none() {
            let corners = [[0.0, 0.0], [iw, ih]].map(|point| screen.to_screen(point));
            self.lay_plain(corners, VECTOR_PAPER, lay);
        }
        for tile in tiles {
            let [left, top] = tile.offset.map(f64::from);
            let [w, h] = tile.size.map(f64::from);
            let corners = [[left, top], [left + w, top + h]].map(|p| screen.to_screen(p));
            if !(images.there)(tile.path) {
                self.lay_plain(corners, VECTOR_PAPER, lay);
                continue;
            }
            let quad = Quad::new(
                tile.path,
                rectangle(corners),
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                1.0,
            );
            self.lay_new(&quad, lay);
        }
        self.keep_for(frame, &screen, images);
        self.lay_features(&screen, images, problems, lay);
        self.lay_grid(&screen, [iw, ih], lay);
        Some(screen)
    }

    /// Lays a rectangle of one colour from its top left to its bottom right.
    fn lay_plain(&mut self, corners: [[f64; 2]; 2], tint: [f64; 4], lay: &mut Lay<'_>) {
        let quad = Quad::new(WHITE, rectangle(corners), [[0.5; 2]; 4], 1.0).tinted(tint);
        self.lay_new(&quad, lay);
    }

    /// Lays a quad worked out for this frame alone.
    fn lay_new(&mut self, quad: &Quad, lay: &mut Lay<'_>) {
        self.built += 1;
        lay(quad, quad.corners);
    }

    /// Makes what is kept that of the frame's sheet at the screen's zoom.
    fn keep_for(&mut self, frame: &MapFrame, screen: &Screen<'_>, images: &mut Images<'_>) {
        let same = self
            .sheet
            .as_ref()
            .is_some_and(|kept| Arc::ptr_eq(kept, &frame.sheet) || **kept == *frame.sheet);
        if !same || self.pixels != screen.pixels {
            self.clear();
            self.features = features_of(&frame.sheet);
            self.body = frame.sheet.body_image_triangles();
            match vector::font_size(&frame.sheet, images.size_of) {
                Ok(size) => self.font = size,
                Err(problem) => self.font_problem = Some(problem),
            }
            self.pixels = screen.pixels;
        }
        self.sheet = Some(frame.sheet.clone());
        if self.zoom != screen.zoom {
            self.zoom = screen.zoom;
            self.grid = None;
            for feature in &mut self.features {
                feature.quads = None;
            }
        }
    }

    /// Lays the features in view.
    fn lay_features(
        &mut self,
        screen: &Screen<'_>,
        images: &mut Images<'_>,
        problems: &mut Vec<String>,
        lay: &mut Lay<'_>,
    ) {
        let Some(layer) = screen.sheet.vector_layer() else {
            return;
        };
        let paper = screen.paper();
        problems.extend(self.font_problem.iter().cloned());
        let font = screen
            .sheet
            .font
            .as_ref()
            .zip(self.font)
            .map(|(font, size)| Font { font, size });
        let mut told: Vec<&str> = Vec::new();
        for kept in &mut self.features {
            let Some(feature) = layer.features.get(kept.index) else {
                continue;
            };
            let reach = vector::reach_px(feature, &paper, font);
            let [low, high] = kept.bounds.map(|point| screen.to_screen(point));
            let grown = [
                [low[0] - reach, low[1] - reach],
                [high[0] + reach, high[1] + reach],
            ];
            if outside(rectangle(grown), screen.size) {
                continue;
            }
            let symbol = if let VectorKind::Point { image, .. } = &feature.kind {
                if !self.symbols.contains_key(image) {
                    let size = vector::symbol_size(image, images);
                    self.symbols.insert(image.clone(), size);
                }
                match self.symbols.get(image) {
                    Some(Ok(size)) => Some(*size),
                    Some(Err(problem)) => {
                        if !told.contains(&image.as_str()) {
                            told.push(image);
                            problems.push(format!(
                                "vector.features[{}].image `{image}`: {problem}.",
                                kept.index
                            ));
                        }
                        continue;
                    }
                    None => continue,
                }
            } else {
                None
            };
            let shift = vector::anchor(feature, screen, font);
            if !shift.iter().all(|side| side.is_finite()) {
                continue;
            }
            let built = &mut self.built;
            let quads = kept.quads.get_or_insert_with(|| {
                let quads = vector::quads(feature, &paper, font, symbol);
                *built += quads.len() as u64;
                quads
            });
            lay_moved(quads, shift, lay);
        }
    }

    /// Lays the grid.
    fn lay_grid(&mut self, screen: &Screen<'_>, [iw, ih]: [f64; 2], lay: &mut Lay<'_>) {
        let (body, built) = (&self.body, &mut self.built);
        let quads = self.grid.get_or_insert_with(|| {
            let paper = screen.paper();
            let body = body.as_ref().map(|triangles| {
                triangles
                    .iter()
                    .map(|triangle| triangle.map(|point| paper.to_screen(point)))
                    .collect::<Vec<_>>()
            });
            let lines = grid(&paper, iw, ih, max_grid_lines(body.as_ref().map(Vec::len)));
            let mut quads = Vec::new();
            clip_grid_quads(lines, body.as_deref(), &mut quads);
            *built += quads.len() as u64;
            quads
        });
        lay_moved(quads, screen.to_screen([0.0; 2]), lay);
    }
}

/// The features of a sheet in the order they are drawn: by their layer, then as in the file.
fn features_of(sheet: &MapSheet) -> Vec<Feature> {
    let Some(layer) = sheet.vector_layer() else {
        return Vec::new();
    };
    let mut order: Vec<(i32, usize, &VectorFeature)> = layer
        .features
        .iter()
        .enumerate()
        .map(|(index, feature)| (feature.layer, index, feature))
        .collect();
    order.sort_by_key(|(layer, index, _)| (*layer, *index));
    order
        .into_iter()
        .map(|(_, index, feature)| Feature {
            index,
            bounds: vector::bounds(feature, sheet),
            quads: None,
        })
        .collect()
}

/// The corners of the rectangle between its top left and its bottom right.
fn rectangle([[left, top], [right, bottom]]: [[f64; 2]; 2]) -> [[f64; 2]; 4] {
    [[left, top], [right, top], [right, bottom], [left, bottom]]
}

/// Lays the kept `quads` of the paper, moved by `shift`.
fn lay_moved(quads: &[Quad], shift: [f64; 2], lay: &mut Lay<'_>) {
    for quad in quads {
        let corners = quad.corners.map(|[x, y]| [x + shift[0], y + shift[1]]);
        lay(quad, corners);
    }
}

/// Whether nothing of a quad with these corners falls on a picture of `size`: all of them
/// lie beyond one of its sides. One with a corner that is not a number is never outside.
pub(crate) fn outside(corners: [[f64; 2]; 4], size: [f64; 2]) -> bool {
    corners.iter().all(|[x, _]| *x < 0.0)
        || corners.iter().all(|[x, _]| *x > size[0])
        || corners.iter().all(|[_, y]| *y < 0.0)
        || corners.iter().all(|[_, y]| *y > size[1])
}
