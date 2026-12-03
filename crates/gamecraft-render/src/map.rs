//! The map screen (`docs/design/map.md`) laid out on a picture, GPU-free: where a pack's
//! sheet falls with the world-to-image transform of its data under a pan and a zoom, the grid
//! the sheet declares, the tools a player reads it with (the grid reference under the cursor,
//! a ruler, a protractor, freehand lines, markers with short text) and a held compass laid on
//! it, all as quads ([`Quad`]) for the sprites to draw over the picture. The window does it
//! every frame while the map is open; a picture does it once (`view.render`'s `follow.map`):
//! the same frame gives the same quads, wherever it is asked for.
//!
//! **The view** ([`MapView`]): the world point under the middle of the picture, and the zoom,
//! a multiplier of the sheet's own scale (1: one pixel of the image is one pixel of the
//! picture). A zoom that is not above 0 shows the whole sheet ([`fit_zoom`]);
//! [`resolve`] applies that and keeps the view on the sheet: the zoom never under the fit nor
//! over the sheet's [`max_zoom`], and the middle of the picture never leaves the sheet.
//!
//! **The picture** ([`Screen`]): the sheet's image is a rectangle in image pixels (u right, v
//! down); the world's turn is inside the sheet's transform, so on the picture the sheet is
//! that rectangle scaled by the zoom and moved until the view's centre is under the middle.
//! Everything else is placed in image pixels and scaled the same way, so the grid, the lines
//! drawn and the compass stay on the paper when the sheet is turned.
//!
//! **Readouts** (the grid reference under the cursor, the ruler's distance and bearing, the
//! protractor's bearing) are drawn in a bitmap font of the pack ([`BitmapFont`], the held
//! view's): the window draws no text of its own. Without a font nothing is written.

mod vector;

pub(crate) use vector::check_symbol_dimensions;

use crate::held_view::{self, Face, Quad, Transform, Values};
use crate::sprites::{LINE, WHITE};
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_project::{MapNotes, MapSheet, Marker, bearing, distance_m};
use gamecraft_world::held_view::BitmapFont;
use std::sync::Arc;

/// The default maximum enlargement over the sheet's own pixels.
pub const ZOOM_MAX: f64 = 8.0;
/// What one notch of the wheel multiplies the zoom by.
pub const ZOOM_STEP: f64 = 1.25;
/// The share of the picture the whole sheet takes when it fits (a margin shows the table
/// round the paper).
const FIT_MARGIN: f64 = 0.96;
/// Most quads the grid draws: past it, every n-th line is drawn.
const MAX_GRID_QUADS: usize = 4096;
/// Budget for pieces of grid ink after clipping to a complex body.
const MAX_CLIPPED_GRID_QUADS: usize = 65_536;
/// The intersection of a quad and one triangle has at most seven corners.
const MAX_PIECES_PER_CLIP: usize = 5;
/// Most lines of one direction a grid is counted as, whatever the sheet and the square.
const MAX_GRID_LINES: f64 = 1_000_000.0;
/// The sheet's compass as a share of its size when it is raised (its face is laid out for the
/// whole picture and shrunk to this).
pub const COMPASS_SCALE: f64 = 0.35;

const BACKGROUND: [f64; 4] = [0.035, 0.03, 0.026, 1.0];
const VECTOR_PAPER: [f64; 4] = [0.72, 0.67, 0.58, 1.0];
const GRID: [f64; 4] = [0.12, 0.09, 0.06, 0.5];
/// The core of a grid line at zoom 1, pixels; it grows with the zoom, as the print does.
const GRID_CORE_PX: f64 = 0.6;
const PENCIL: [f64; 4] = [0.78, 0.09, 0.06, 0.92];
/// The core of a drawn line at zoom 1, pixels; it grows with the zoom, as drawn on the paper.
const PENCIL_CORE_PX: f64 = 1.2;
const MARKER: [f64; 4] = [0.9, 0.12, 0.06, 1.0];
/// Half the length of a marker's cross, pixels.
const MARKER_HALF_PX: f64 = 5.0;
const TOOL: [f64; 4] = [0.98, 0.93, 0.78, 0.95];
/// The core of a tool's line (a ruler, a protractor, the cursor), pixels: a tool's own, it
/// does not grow with the zoom.
const TOOL_CORE_PX: f64 = 1.0;
const CURSOR: [f64; 4] = [1.0, 1.0, 1.0, 0.9];
const CURSOR_ARM_PX: f64 = 7.0;
const CURSOR_GAP_PX: f64 = 3.0;
const BACKING: [f64; 4] = [0.0, 0.0, 0.0, 0.65];
const READOUT_MARGIN_PX: f64 = 10.0;
const READOUT_PAD_PX: [f64; 2] = [5.0, 3.0];
/// The protractor's ring, pixels from its centre.
const RING_PX: f64 = 90.0;
const RING_SEGMENTS: usize = 72;

/// How much of a sheet a picture shows: the world point under the middle of the picture and
/// the zoom, a multiplier of the sheet's own scale (1: one pixel of the image is one pixel of
/// the picture). A zoom that is not above 0, or not a number, shows the whole sheet from its
/// middle ([`MapView::WHOLE`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapView {
    /// The world point under the picture's middle, `[x, z]` metres.
    pub centre_m: [f64; 2],
    /// The zoom: a multiplier of the sheet's own scale.
    pub zoom: f64,
}

impl MapView {
    /// The whole sheet, from its middle.
    pub const WHOLE: MapView = MapView {
        centre_m: [f64::NAN; 2],
        zoom: 0.0,
    };

    /// A view of `zoom` about `centre_m` (anything that is not a zoom above 0 is the whole
    /// sheet).
    pub fn at(centre_m: [f64; 2], zoom: f64) -> MapView {
        MapView { centre_m, zoom }
    }

    /// Whether the view asks for the whole sheet (and not for a zoom).
    pub fn whole(&self) -> bool {
        !(self.zoom.is_finite() && self.zoom > 0.0)
    }
}

/// The sheet's own scale: pixels of its image a metre of the world takes, from its control
/// points. `0` when they give none (they are refused as a sheet, so a program built this).
pub fn sheet_scale(sheet: &MapSheet) -> f64 {
    let t = &sheet.world_to_image;
    let [wx, wz] = [t.b[0] - t.a[0], t.b[1] - t.a[1]];
    let [iu, iv] = [t.b_px[0] - t.a_px[0], t.b_px[1] - t.a_px[1]];
    let world = wx.phypot(wz);
    let image = iu.phypot(iv);
    if world.is_finite() && world > 0.0 && image.is_finite() {
        image / world
    } else {
        0.0
    }
}

/// The zoom at which the whole sheet of `pixels` fits a picture of `size`, with a margin:
/// [`MapView::WHOLE`] resolved. `1` for a picture of no size or an image of no pixels.
pub fn fit_zoom(size: [f64; 2], pixels: Option<(u32, u32)>) -> f64 {
    fit_dimensions(size, raster_size(pixels))
}

fn raster_size(pixels: Option<(u32, u32)>) -> Option<[f64; 2]> {
    pixels.map(|(w, h)| [f64::from(w.max(1)), f64::from(h.max(1))])
}

fn sheet_size(sheet: &MapSheet, pixels: Option<(u32, u32)>) -> Option<[f64; 2]> {
    if sheet.image.is_none() {
        let [[x_min, z_min], [x_max, z_max]] = sheet.vector_layer()?.extent_m;
        Some([x_max - x_min, z_max - z_min])
    } else {
        raster_size(pixels)
    }
}

fn fit_dimensions(size: [f64; 2], dimensions: Option<[f64; 2]>) -> f64 {
    let Some([iw, ih]) = dimensions else {
        return 1.0;
    };
    if !(size[0] > 0.0 && size[1] > 0.0 && iw > 0.0 && ih > 0.0) {
        return 1.0;
    }
    (size[0] / iw).min(size[1] / ih) * FIT_MARGIN
}

/// Maximum relative zoom from the sheet's world-scale cap, or the default enlargement.
pub fn max_zoom(sheet: &MapSheet) -> f64 {
    let Some(cap) = sheet.max_zoom_px_per_m else {
        return ZOOM_MAX;
    };
    let zoom = cap / sheet_scale(sheet);
    if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        ZOOM_MAX
    }
}

/// Fit the whole sheet while respecting its maximum world scale.
pub fn fit_sheet_zoom(sheet: &MapSheet, size: [f64; 2], pixels: Option<(u32, u32)>) -> f64 {
    let fit = fit_dimensions(size, sheet_size(sheet, pixels));
    if sheet.image.is_some() && sheet.max_zoom_px_per_m.is_none() {
        // Historically a small raster could start above the nominal enlargement limit.
        fit
    } else {
        fit.min(max_zoom(sheet))
    }
}

/// [`MapView::WHOLE`] made a view: a zoom that is not above 0 becomes the fit, a zoom is
/// never under the fit nor over [`max_zoom`], and the centre is kept on the sheet (a sheet
/// that fits whole in a direction is centred on it). Without the image's pixels the view is
/// given as it is, its zoom made positive.
pub fn resolve(
    sheet: &MapSheet,
    view: MapView,
    size: [f64; 2],
    pixels: Option<(u32, u32)>,
) -> MapView {
    let Some([iw, ih]) = sheet_size(sheet, pixels) else {
        return MapView {
            centre_m: view.centre_m,
            zoom: positive(view.zoom).min(max_zoom(sheet)),
        };
    };
    let fit = fit_sheet_zoom(sheet, size, pixels);
    let zoom = if view.whole() {
        fit
    } else {
        view.zoom.clamp(fit, max_zoom(sheet).max(fit))
    };
    if !(size[0] > 0.0 && size[1] > 0.0 && zoom > 0.0) {
        return MapView {
            centre_m: view.centre_m,
            zoom: positive(zoom),
        };
    }
    let [mut cu, mut cv] = sheet.world_to_image(view.centre_m[0], view.centre_m[1]);
    if !(cu.is_finite() && cv.is_finite()) {
        (cu, cv) = (iw * 0.5, ih * 0.5);
    }
    let cu = clamp_axis(cu, iw, size[0] / zoom);
    let cv = clamp_axis(cv, ih, size[1] / zoom);
    MapView {
        centre_m: sheet.image_to_world(cu, cv),
        zoom,
    }
}

fn positive(zoom: f64) -> f64 {
    if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    }
}

/// Where the middle of the picture lies along an axis of the sheet: a sheet that fits whole
/// is centred; otherwise the middle stays between the middle of the shown part and its
/// mirror image at the other edge.
fn clamp_axis(middle: f64, sheet: f64, shown: f64) -> f64 {
    if shown >= sheet || !(shown.is_finite() && shown > 0.0) {
        sheet * 0.5
    } else {
        middle.clamp(shown * 0.5, sheet - shown * 0.5)
    }
}

/// The view after the sheet was dragged by `by_px` (pixels of the picture: the paper follows
/// the cursor) at `zoom`. The view before when its centre is not a number.
pub fn panned(sheet: &MapSheet, from: MapView, by_px: [f64; 2], zoom: f64) -> MapView {
    let zoom = positive(zoom);
    let [cu, cv] = sheet.world_to_image(from.centre_m[0], from.centre_m[1]);
    if !(cu.is_finite() && cv.is_finite() && by_px[0].is_finite() && by_px[1].is_finite()) {
        return from;
    }
    MapView {
        centre_m: sheet.image_to_world(cu - by_px[0] / zoom, cv - by_px[1] / zoom),
        zoom,
    }
}

/// The view zoomed from `from_zoom` to `zoom` about the point `at_px` of a picture of
/// `size`: the world point under `at_px` stays under it. The view before when its centre is
/// not a number.
pub fn zoomed(
    sheet: &MapSheet,
    from: MapView,
    from_zoom: f64,
    at_px: [f64; 2],
    size: [f64; 2],
    zoom: f64,
) -> MapView {
    let from_zoom = positive(from_zoom);
    let mut ceiling = max_zoom(sheet);
    if sheet.image.is_some() && sheet.max_zoom_px_per_m.is_none() {
        ceiling = ceiling.max(from_zoom);
    }
    let zoom = positive(zoom).min(ceiling);
    if zoom == from_zoom {
        return MapView::at(from.centre_m, zoom);
    }
    let [cu, cv] = sheet.world_to_image(from.centre_m[0], from.centre_m[1]);
    if !(cu.is_finite() && cv.is_finite() && at_px[0].is_finite() && at_px[1].is_finite()) {
        return from;
    }
    // The image point under the cursor with the view before.
    let (u, v) = (
        cu + (at_px[0] - size[0] * 0.5) / from_zoom,
        cv + (at_px[1] - size[1] * 0.5) / from_zoom,
    );
    MapView {
        centre_m: sheet.image_to_world(
            u - (at_px[0] - size[0] * 0.5) / zoom,
            v - (at_px[1] - size[1] * 0.5) / zoom,
        ),
        zoom,
    }
}

/// A sheet on a picture of `size` pixels: where an image point or a world point falls on the
/// picture, and back, for a [`MapView`] resolved with the image's `pixels` ([`resolve`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen<'a> {
    sheet: &'a MapSheet,
    /// The image point under the picture's middle.
    centre: [f64; 2],
    zoom: f64,
    size: [f64; 2],
    pixels: Option<(u32, u32)>,
}

impl<'a> Screen<'a> {
    /// The sheet `sheet` shown as `view` asks on a picture of `size`, its image `pixels` wide
    /// and tall (`None`: unknown, as when its file was not handed over: the zoom is then the
    /// view's own, or 1).
    pub fn new(
        sheet: &'a MapSheet,
        view: MapView,
        size: [f64; 2],
        pixels: Option<(u32, u32)>,
    ) -> Screen<'a> {
        let view = resolve(sheet, view, size, pixels);
        let centre = sheet.world_to_image(view.centre_m[0], view.centre_m[1]);
        let centre = if centre[0].is_finite() && centre[1].is_finite() {
            centre
        } else {
            sheet_size(sheet, pixels).map_or([0.0; 2], |size| size.map(|side| side * 0.5))
        };
        Screen {
            sheet,
            centre,
            zoom: positive(view.zoom),
            size,
            pixels,
        }
    }

    /// The picture's size.
    pub fn size(&self) -> [f64; 2] {
        self.size
    }

    /// The zoom in effect ([`resolve`]).
    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    /// The view in effect.
    pub fn view(&self) -> MapView {
        MapView {
            centre_m: self.sheet.image_to_world(self.centre[0], self.centre[1]),
            zoom: self.zoom,
        }
    }

    /// The image's pixels, when they are known.
    pub fn pixels(&self) -> Option<(u32, u32)> {
        self.pixels
    }

    /// Where the image point `at_image` (pixels, u right, v down) falls on the picture.
    pub fn to_screen(&self, at_image: [f64; 2]) -> [f64; 2] {
        [
            self.size[0] * 0.5 + (at_image[0] - self.centre[0]) * self.zoom,
            self.size[1] * 0.5 + (at_image[1] - self.centre[1]) * self.zoom,
        ]
    }

    /// The image point under `at_screen` (pixels of the picture).
    pub fn to_image(&self, at_screen: [f64; 2]) -> [f64; 2] {
        [
            self.centre[0] + (at_screen[0] - self.size[0] * 0.5) / self.zoom,
            self.centre[1] + (at_screen[1] - self.size[1] * 0.5) / self.zoom,
        ]
    }

    /// Where the world point `at_m` (`[x, z]` metres) falls on the picture.
    pub fn world_to_screen(&self, at_m: [f64; 2]) -> [f64; 2] {
        self.to_screen(self.sheet.world_to_image(at_m[0], at_m[1]))
    }

    /// The world point under `at_screen`, metres.
    pub fn screen_to_world(&self, at_screen: [f64; 2]) -> [f64; 2] {
        let [u, v] = self.to_image(at_screen);
        self.sheet.image_to_world(u, v)
    }

    /// Metres of the world a pixel of the picture shows.
    pub fn metres_per_px(&self) -> f64 {
        let scale = sheet_scale(self.sheet) * self.zoom;
        if scale.is_finite() && scale > 0.0 {
            1.0 / scale
        } else {
            f64::INFINITY
        }
    }

    /// Whether `at_screen` lies inside the sheet's raster or vector-only extent.
    pub fn on_sheet(&self, at_screen: [f64; 2]) -> bool {
        let Some([w, h]) = sheet_size(self.sheet, self.pixels) else {
            return false;
        };
        let [u, v] = self.to_image(at_screen);
        u >= 0.0 && v >= 0.0 && u <= w && v <= h
    }

    /// Unit vectors on the picture (pixels) of the world's east and north: the image's right
    /// and up when the sheet is not turned, turned with it when it is. Zero vectors when the
    /// sheet has no scale.
    fn axes(&self) -> ([f64; 2], [f64; 2]) {
        let here = self.screen_to_world([self.size[0] * 0.5, self.size[1] * 0.5]);
        let unit = |to: [f64; 2]| {
            let d = [
                self.world_to_screen(to)[0] - self.size[0] * 0.5,
                self.world_to_screen(to)[1] - self.size[1] * 0.5,
            ];
            let len = d[0].phypot(d[1]);
            if len.is_finite() && len > 0.0 {
                [d[0] / len, d[1] / len]
            } else {
                [0.0; 2]
            }
        };
        (
            unit([here[0] + 1.0, here[1]]),
            unit([here[0], here[1] - 1.0]),
        )
    }
}

/// The tool in the player's hand on the map (`docs/design/map.md`, *The tools*): cycled by
/// the `map_tool` action. With `None` a drag pans the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// No tool: a drag pans.
    None,
    /// A ruler: a drag measures from the press to the release.
    Ruler,
    /// A protractor: a press sets its centre, the drag its arm.
    Protractor,
    /// A pencil: a drag draws a line on the sheet.
    Pencil,
    /// A marker: a press sets its point, the keys typed are its text.
    Marker,
}

impl Tool {
    /// The tools in the order the key cycles them.
    pub const ALL: [Tool; 5] = [
        Tool::None,
        Tool::Ruler,
        Tool::Protractor,
        Tool::Pencil,
        Tool::Marker,
    ];

    /// The tool after this one, around to the first.
    pub fn next(self) -> Tool {
        match self {
            Tool::None => Tool::Ruler,
            Tool::Ruler => Tool::Protractor,
            Tool::Protractor => Tool::Pencil,
            Tool::Pencil => Tool::Marker,
            Tool::Marker => Tool::None,
        }
    }

    /// Its name, as a notice and `input.actions` say it.
    pub fn name(self) -> &'static str {
        match self {
            Tool::None => "none",
            Tool::Ruler => "ruler",
            Tool::Protractor => "protractor",
            Tool::Pencil => "pencil",
            Tool::Marker => "marker",
        }
    }

    /// What it does, for a notice.
    pub fn label(self) -> &'static str {
        match self {
            Tool::None => "no tool: drag pans, the wheel zooms",
            Tool::Ruler => "ruler: drag to measure a distance and its bearing",
            Tool::Protractor => "protractor: press where to measure a bearing from, drag to it",
            Tool::Pencil => "pencil: drag to draw on the sheet",
            Tool::Marker => "marker: press where to put one, type its text, Enter keeps it",
        }
    }
}

/// The protractor on a sheet: its centre and, once the arm is set, where the arm points
/// (world metres).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Protractor {
    /// The point bearings are measured from, `[x, z]` metres.
    pub centre_m: [f64; 2],
    /// Where its arm points, `[x, z]` metres; `None` until the player drags it.
    pub arm_m: Option<[f64; 2]>,
}

/// The held compass laid on the sheet, where the player dragged it: the item's declaration
/// (the attachment's `held_view`), where its card points and what its readouts say. The
/// window's needle turns the card with the character's heading, as it does raised.
#[derive(Clone, Debug, PartialEq)]
pub struct CompassOnSheet {
    /// The compass's declaration.
    pub view: Arc<gamecraft_world::HeldView>,
    /// Where its card points, degrees clockwise on the picture
    /// ([`held_view::Needle::card_deg`]).
    pub card_deg: f64,
    /// What its readouts say.
    pub values: Values,
    /// Where the player laid it, `[x, z]` metres.
    pub at_m: [f64; 2],
}

/// Everything a picture shows of a sheet ([`quads`]): the sheet and the view, the cursor, the
/// notes drawn in private and what is being drawn, the tools, the font the readouts are
/// written in and the compass laid on it. The window sets it on the renderer every frame
/// while the map is open; a picture sets it once.
#[derive(Clone, Debug, PartialEq)]
pub struct MapFrame {
    /// The sheet.
    pub sheet: Arc<MapSheet>,
    /// How much of it the picture shows.
    pub view: MapView,
    /// Where the cursor is on the picture, pixels; `None` when it is not on it.
    pub cursor_px: Option<[f64; 2]>,
    /// The notes kept: the lines drawn and the markers put.
    pub notes: Arc<MapNotes>,
    /// The line being drawn, its points so far (world metres).
    pub stroke_in_hand: Option<Vec<[f64; 2]>>,
    /// The marker being typed: where it was put and what is typed so far.
    pub marker_in_hand: Option<Marker>,
    /// The ruler, from and to (world metres).
    pub ruler_m: Option<[[f64; 2]; 2]>,
    /// The protractor.
    pub protractor: Option<Protractor>,
    /// The fallback font (the held view's of what the character carries); the sheet's own
    /// font takes precedence, and without either nothing is written.
    pub font: Option<Arc<BitmapFont>>,
    /// The compass laid on the sheet, when the character carries one and the player laid it.
    pub compass: Option<CompassOnSheet>,
}

impl MapFrame {
    /// A frame of `sheet`, shown whole, with empty notes and nothing in hand.
    pub fn new(sheet: Arc<MapSheet>) -> MapFrame {
        MapFrame {
            sheet,
            view: MapView::WHOLE,
            cursor_px: None,
            notes: Arc::new(MapNotes::new()),
            stroke_in_hand: None,
            marker_in_hand: None,
            ruler_m: None,
            protractor: None,
            font: None,
            compass: None,
        }
    }

    /// The compass's card on a picture of `size` with the sheet's image `pixels` wide and
    /// tall: where its middle falls and its radius, both pixels (the card is twice that
    /// across). `None` without a compass that has a card, or laid off the sheet.
    pub fn compass_card_px(
        &self,
        size: [f64; 2],
        pixels: Option<(u32, u32)>,
    ) -> Option<([f64; 2], f64)> {
        let compass = self.compass.as_ref()?;
        let card = compass.view.needle.as_ref()?;
        let screen = Screen::new(&self.sheet, self.view, size, pixels);
        let centre = screen.world_to_screen(compass.at_m);
        if !(centre[0].is_finite() && centre[1].is_finite()) {
            return None;
        }
        Some((centre, card.radius * size[1].max(0.0) * COMPASS_SCALE))
    }
}

/// Where the middle of a laid compass's frame falls so that its card is where the player laid
/// it. The face is laid out as the raised view's is ([`Face`]), with the card at the pack's
/// `centre` share of the picture, so the frame moves by the card's distance from the
/// picture's middle, scaled as the face is.
fn laid_frame_at(compass: &CompassOnSheet, laid: [f64; 2], size: [f64; 2]) -> [f64; 2] {
    let offset = compass.view.needle.as_ref().map_or([0.0; 2], |card| {
        [
            (card.centre[0] - 0.5) * size[0] * COMPASS_SCALE,
            (card.centre[1] - 0.5) * size[1] * COMPASS_SCALE,
        ]
    });
    [laid[0] - offset[0], laid[1] - offset[1]]
}

/// Everything the frame draws on a picture of `size` pixels, in the order to draw it: the
/// table, the sheet, its grid, the notes, the tools, the compass, the cursor and its grid
/// reference. `size_of` gives an image's pixels, or `None` when it was not handed over: the
/// sheet's image missing, only the table is drawn and the second of the pair says so.
pub fn quads(
    frame: &MapFrame,
    size: [f64; 2],
    size_of: &mut dyn FnMut(&str) -> Option<(u32, u32)>,
) -> (Vec<Quad>, Vec<String>) {
    quads_with_symbol_check(frame, size, size_of, &mut |_| Ok(()))
}

/// The actual renderer preflights symbol headers before loading their pixel data.
pub(crate) fn quads_with_symbol_check(
    frame: &MapFrame,
    size: [f64; 2],
    size_of: &mut dyn FnMut(&str) -> Option<(u32, u32)>,
    check_symbol: &mut dyn FnMut(&str) -> Result<(), String>,
) -> (Vec<Quad>, Vec<String>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    if !(size[0] > 0.0 && size[1] > 0.0 && size[0].is_finite() && size[1].is_finite()) {
        return (out, problems);
    }
    // The table under the paper.
    out.push(
        Quad::new(
            WHITE,
            [
                [0.0, 0.0],
                [size[0], 0.0],
                [size[0], size[1]],
                [0.0, size[1]],
            ],
            [[0.5, 0.5]; 4],
            1.0,
        )
        .tinted(BACKGROUND),
    );
    let sheet = frame.sheet.as_ref();
    let (pixels, tiles) = if let Some(image) = &sheet.image {
        match image.layout(size_of) {
            Ok(layout) => (Some(layout.pixels), layout.tiles),
            Err(problem) => {
                problems.push(format!(
                    "The sheet `{}` is not drawn: {problem}.",
                    sheet.name
                ));
                return (out, problems);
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
        return (out, problems);
    };
    let screen = Screen::new(sheet, frame.view, size, pixels);
    if sheet.image.is_none() {
        out.push(
            Quad::new(
                WHITE,
                [[0.0, 0.0], [iw, 0.0], [iw, ih], [0.0, ih]].map(|point| screen.to_screen(point)),
                [[0.5; 2]; 4],
                1.0,
            )
            .tinted(VECTOR_PAPER),
        );
    }
    for tile in tiles {
        let [left, top] = tile.offset.map(f64::from);
        let [w, h] = tile.size.map(f64::from);
        let (right, bottom) = (left + w, top + h);
        out.push(Quad::new(
            tile.path,
            [[left, top], [right, top], [right, bottom], [left, bottom]]
                .map(|p| screen.to_screen(p)),
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            1.0,
        ));
    }
    if let Some(layer) = sheet.vector_layer() {
        vector::draw(
            layer,
            &screen,
            size_of,
            check_symbol,
            &mut out,
            &mut problems,
        );
    }
    let body = sheet.body_image_triangles().map(|triangles| {
        triangles
            .into_iter()
            .map(|triangle| triangle.map(|point| screen.to_screen(point)))
            .collect::<Vec<_>>()
    });
    let max_grid_lines = body.as_ref().map_or(MAX_GRID_QUADS, |triangles| {
        let pieces = triangles.len().saturating_mul(MAX_PIECES_PER_CLIP).max(1);
        // Spacing is shared by the two grid axes. Their final lines can round up separately.
        (MAX_CLIPPED_GRID_QUADS / pieces)
            .saturating_sub(1)
            .clamp(1, MAX_GRID_QUADS)
    });
    clip_grid_quads(
        grid(&screen, iw, ih, max_grid_lines),
        body.as_deref(),
        &mut out,
    );
    // What is drawn on the paper, in the pack's pencil, grows with the zoom as the paper does.
    let pencil_core = PENCIL_CORE_PX * screen.zoom().max(1.0);
    for stroke in &frame.notes.strokes {
        out.extend(polyline(
            &stroke
                .points
                .iter()
                .map(|p| screen.world_to_screen(*p))
                .collect::<Vec<_>>(),
            pencil_core,
            PENCIL,
        ));
    }
    if let Some(stroke) = &frame.stroke_in_hand {
        out.extend(polyline(
            &stroke
                .iter()
                .map(|p| screen.world_to_screen(*p))
                .collect::<Vec<_>>(),
            pencil_core,
            PENCIL,
        ));
    }
    let font = sheet.font.as_ref().or(frame.font.as_deref()).and_then(|f| {
        size_of(&f.image).map(|pixels| Font {
            font: f,
            size: pixels,
        })
    });
    for marker in &frame.notes.markers {
        out.extend(marker_quads(marker, &screen, font, size));
    }
    if let Some(marker) = &frame.marker_in_hand {
        out.extend(marker_quads(marker, &screen, font, size));
    }
    if let Some([from, to]) = frame.ruler_m {
        ruler_quads(from, to, &screen, font, size, &mut out);
    }
    if let Some(protractor) = frame.protractor {
        protractor_quads(protractor, &screen, font, size, &mut out);
    }
    if let Some(compass) = &frame.compass {
        let laid = screen.world_to_screen(compass.at_m);
        let place = Transform::at(laid_frame_at(compass, laid, size), COMPASS_SCALE, 0.0);
        out.extend(held_view::face(
            &compass.view,
            &Face {
                size,
                card_deg: compass.card_deg,
                values: &compass.values,
                alpha: 1.0,
                place: &place,
            },
            size_of,
        ));
    }
    // The cursor, and under it the grid reference.
    if let Some(cursor) = frame.cursor_px
        && cursor[0].is_finite()
        && cursor[1].is_finite()
    {
        for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            if let Some(quad) = line(
                [
                    cursor[0] + dx * CURSOR_GAP_PX,
                    cursor[1] + dy * CURSOR_GAP_PX,
                ],
                [
                    cursor[0] + dx * (CURSOR_GAP_PX + CURSOR_ARM_PX),
                    cursor[1] + dy * (CURSOR_GAP_PX + CURSOR_ARM_PX),
                ],
                TOOL_CORE_PX,
                CURSOR,
            ) {
                out.push(quad);
            }
        }
        let world = screen.screen_to_world(cursor);
        let reference = sheet.grid_reference(world[0], world[1]);
        if screen.on_sheet(cursor)
            && body
                .as_ref()
                .is_none_or(|tris| tris.iter().any(|tri| inside_triangle(cursor, *tri)))
            && !reference.is_empty()
            && let Some((width, height)) = font.and_then(|f| text_box(f, size, &reference))
        {
            let centre = if body.is_some() {
                [cursor[0], cursor[1] + READOUT_MARGIN_PX + height * 0.5]
            } else {
                [
                    READOUT_MARGIN_PX + width * 0.5,
                    size[1] - READOUT_MARGIN_PX - height * 0.5,
                ]
            };
            let mut reference_quads = Vec::new();
            readout(font, size, &reference, centre, &mut reference_quads);
            clip_grid_quads(reference_quads, body.as_deref(), &mut out);
        }
    }
    (out, problems)
}

/// The pack's font as the frame draws it: its declaration and its image's pixels.
#[derive(Clone, Copy)]
struct Font<'a> {
    font: &'a BitmapFont,
    size: (u32, u32),
}

/// How wide and tall `text` is in the font on a picture of `size`, its glyphs' box.
fn text_box(font: Font<'_>, size: [f64; 2], text: &str) -> Option<(f64, f64)> {
    let height = font.font.height * size[1];
    let width = held_view::text_width(font.font, font.size, text, height);
    if width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite() {
        Some((width, height))
    } else {
        None
    }
}

/// A readout: `text` centred on `centre` over a dark backing, in the font. Nothing without
/// a font.
fn readout(
    font: Option<Font<'_>>,
    size: [f64; 2],
    text: &str,
    centre: [f64; 2],
    out: &mut Vec<Quad>,
) {
    let Some(font) = font else {
        return;
    };
    let Some((width, height)) = text_box(font, size, text) else {
        return;
    };
    if !(centre[0].is_finite() && centre[1].is_finite()) {
        return;
    }
    let (x0, y0) = (
        centre[0] - width * 0.5 - READOUT_PAD_PX[0],
        centre[1] - height * 0.5 - READOUT_PAD_PX[1],
    );
    let (x1, y1) = (
        centre[0] + width * 0.5 + READOUT_PAD_PX[0],
        centre[1] + height * 0.5 + READOUT_PAD_PX[1],
    );
    out.push(
        Quad::new(
            WHITE,
            [[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            [[0.5, 0.5]; 4],
            BACKING[3],
        )
        .tinted([BACKING[0], BACKING[1], BACKING[2], 1.0]),
    );
    out.extend(held_view::text_quads(
        font.font, font.size, text, centre, height, 1.0,
    ));
}

/// A line from `a` to `b` (pixels) with a core of `core_px`: the renderer's line profile,
/// a core wide and a pixel more on either side for the soft edge. `None` for no line (the
/// ends together, or not numbers).
fn line(a: [f64; 2], b: [f64; 2], core_px: f64, tint: [f64; 4]) -> Option<Quad> {
    let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    let len = dx.phypot(dy);
    if !(len.is_finite() && len > 0.0) {
        return None;
    }
    let half = (core_px.max(0.0) + 2.0) * 0.5;
    let [nx, ny] = [-dy / len * half, dx / len * half];
    let corner = |p: [f64; 2], sign: f64| [p[0] + nx * sign, p[1] + ny * sign];
    Some(
        Quad::new(
            LINE,
            [
                corner(a, 1.0),
                corner(b, 1.0),
                corner(b, -1.0),
                corner(a, -1.0),
            ],
            [[0.5, 0.0], [0.5, 0.0], [0.5, 1.0], [0.5, 1.0]],
            tint[3],
        )
        .tinted([tint[0], tint[1], tint[2], 1.0]),
    )
}

/// `points` as a line of a core of `core_px`, a quad a segment.
fn polyline(points: &[[f64; 2]], core_px: f64, tint: [f64; 4]) -> Vec<Quad> {
    points
        .windows(2)
        .filter_map(|pair| match pair {
            [a, b] => line(*a, *b, core_px, tint),
            _ => None,
        })
        .collect()
}

/// A screen point's signed distance from the directed edge, scaled by the edge length.
fn edge_side(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn inside_triangle(point: [f64; 2], [a, b, c]: [[f64; 2]; 3]) -> bool {
    let sign = edge_side(a, b, c).signum();
    [(a, b), (b, c), (c, a)]
        .iter()
        .all(|&(from, to)| edge_side(from, to, point) * sign >= 0.0)
}

#[derive(Clone, Copy)]
struct GridVertex {
    position: [f64; 2],
    uv: [f64; 2],
}

impl GridVertex {
    fn between(self, to: Self, t: f64) -> Self {
        let lerp = |[x, y]: [f64; 2], [u, v]: [f64; 2]| [x + t * (u - x), y + t * (v - y)];
        Self {
            position: lerp(self.position, to.position),
            uv: lerp(self.uv, to.uv),
        }
    }
}

/// Clip the full sprite, including its antialias fringe or glyph mask, and retain the
/// interpolated UVs. Triangles partition a concave body without painting the margins.
fn clip_grid_quads(quads: Vec<Quad>, body: Option<&[[[f64; 2]; 3]]>, out: &mut Vec<Quad>) {
    let Some(body) = body else {
        out.extend(quads);
        return;
    };
    for quad in quads {
        let [a, b, c, d] = quad.corners;
        let [ua, ub, uc, ud] = quad.uv;
        let vertices =
            [(a, ua), (b, ub), (c, uc), (d, ud)].map(|(position, uv)| GridVertex { position, uv });
        let mut polygon = Vec::with_capacity(7);
        let mut clipped = Vec::with_capacity(7);
        for &[a, b, c] in body {
            let winding = edge_side(a, b, c);
            if !winding.is_finite() || winding == 0.0 {
                continue;
            }
            polygon.clear();
            polygon.extend(vertices);
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let Some(&last) = polygon.last() else { break };
                let side =
                    |vertex: GridVertex| edge_side(from, to, vertex.position) * winding.signum();
                let (mut prev, mut old_side) = (last, side(last));
                clipped.clear();
                for &next in &polygon {
                    let new_side = side(next);
                    if (old_side < 0.0) != (new_side < 0.0) {
                        clipped.push(prev.between(next, old_side / (old_side - new_side)));
                    }
                    if new_side >= 0.0 {
                        clipped.push(next);
                    }
                    (prev, old_side) = (next, new_side);
                }
                std::mem::swap(&mut polygon, &mut clipped);
            }
            if let [first, rest @ ..] = polygon.as_slice() {
                for edge in rest.windows(2) {
                    let [second, third] = edge else { continue };
                    if edge_side(first.position, second.position, third.position) == 0.0 {
                        continue;
                    }
                    let corners = [first, second, third, third];
                    let mut triangle = quad.clone();
                    triangle.corners = corners.map(|vertex| vertex.position);
                    triangle.uv = corners.map(|vertex| vertex.uv);
                    out.push(triangle);
                }
            }
        }
    }
}

/// The grid the sheet declares (`grid.square_m` from `grid.origin_m`), drawn over the image
/// (`iw` x `ih` pixels): the lines clipped to the image, a core that grows with the zoom.
/// Every n-th line when there would be more than the given limit; nothing for a sheet
/// whose world does not come out.
fn grid(screen: &Screen<'_>, iw: f64, ih: f64, max_grid_lines: usize) -> Vec<Quad> {
    let sheet = screen.sheet;
    if sheet.grid.world_to_grid.is_some() {
        return framed_grid(screen, iw, ih, max_grid_lines);
    }
    let square = sheet.grid.square_m;
    let Some([ox, oz]) = sheet.grid.origin_m else {
        return Vec::new();
    };
    if !(square.is_finite() && square > 0.0 && ox.is_finite() && oz.is_finite()) {
        return Vec::new();
    }
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for [u, v] in [[0.0, 0.0], [iw, 0.0], [iw, ih], [0.0, ih]] {
        let [x, z] = sheet.image_to_world(u, v);
        low[0] = low[0].min(x);
        low[1] = low[1].min(z);
        high[0] = high[0].max(x);
        high[1] = high[1].max(z);
    }
    if !(low.iter().chain(high.iter()).all(|v| v.is_finite())) {
        return Vec::new();
    }
    // The lines of one direction: the index of the first, and how many, within the sheet.
    let lines = |from: f64, to: f64, origin: f64| -> Option<(f64, usize)> {
        let first = ((from - origin) / square).floor();
        let last = ((to - origin) / square).floor();
        if !(first.is_finite() && last.is_finite()) {
            return None;
        }
        Some((
            first,
            (last - first + 1.0).clamp(0.0, MAX_GRID_LINES) as usize,
        ))
    };
    let Some((kx, nx)) = lines(low[0], high[0], ox) else {
        return Vec::new();
    };
    let Some((kz, nz)) = lines(low[1], high[1], oz) else {
        return Vec::new();
    };
    let step = nx.saturating_add(nz).div_ceil(max_grid_lines).max(1);
    let core = (GRID_CORE_PX * screen.zoom()).max(GRID_CORE_PX);
    let mut out = Vec::new();
    // The easting lines run north to south; the northing lines west to east.
    for i in (0..nx).step_by(step) {
        if let Some(quad) = grid_line(
            screen,
            [ox + (kx + i as f64) * square, oz],
            [0.0, 1.0],
            iw,
            ih,
            core,
        ) {
            out.push(quad);
        }
    }
    for i in (0..nz).step_by(step) {
        if let Some(quad) = grid_line(
            screen,
            [ox, oz + (kz + i as f64) * square],
            [1.0, 0.0],
            iw,
            ih,
            core,
        ) {
            out.push(quad);
        }
    }
    out
}

/// Draw the grid in its own easting/northing frame.
fn framed_grid(screen: &Screen<'_>, iw: f64, ih: f64, max_grid_lines: usize) -> Vec<Quad> {
    let sheet = screen.sheet;
    let square = sheet.grid.square_m;
    if !(square.is_finite() && square > 0.0) {
        return Vec::new();
    }
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for [u, v] in [[0.0, 0.0], [iw, 0.0], [iw, ih], [0.0, ih]] {
        let [x, z] = sheet.image_to_world(u, v);
        let [e, n] = sheet.world_to_grid(x, z);
        if !(e.is_finite() && n.is_finite()) {
            return Vec::new();
        }
        low[0] = low[0].min(e);
        low[1] = low[1].min(n);
        high[0] = high[0].max(e);
        high[1] = high[1].max(n);
    }
    let lines = |lo: f64, hi: f64| -> Option<(f64, usize)> {
        let first = (lo / square).floor();
        let last = (hi / square).floor();
        if !(first.is_finite() && last.is_finite()) {
            return None;
        }
        Some((
            first,
            (last - first + 1.0).clamp(0.0, MAX_GRID_LINES) as usize,
        ))
    };
    let Some((ke, ne)) = lines(low[0], high[0]) else {
        return Vec::new();
    };
    let Some((kn, nn)) = lines(low[1], high[1]) else {
        return Vec::new();
    };
    let step = ne.saturating_add(nn).div_ceil(max_grid_lines).max(1);
    let core = (GRID_CORE_PX * screen.zoom()).max(GRID_CORE_PX);
    let mut out = Vec::new();
    for (first, count, east) in [(ke, ne, true), (kn, nn, false)] {
        for i in (0..count).step_by(step) {
            let coordinate = (first + i as f64) * square;
            let (a, b) = if east {
                ([coordinate, low[1]], [coordinate, high[1]])
            } else {
                ([low[0], coordinate], [high[0], coordinate])
            };
            let a = sheet.grid_to_world(a[0], a[1]);
            let b = sheet.grid_to_world(b[0], b[1]);
            if let Some(quad) = grid_line(screen, a, [b[0] - a[0], b[1] - a[1]], iw, ih, core) {
                out.push(quad);
            }
        }
    }
    out
}

/// The world line through `point` towards `direction` (world metres), drawn where it crosses
/// the image (`iw` x `ih` pixels): clipped in image pixels (Liang and Barsky), then put on the
/// picture. `None` when it misses the image or only touches its corner.
fn grid_line(
    screen: &Screen<'_>,
    point: [f64; 2],
    direction: [f64; 2],
    iw: f64,
    ih: f64,
    core: f64,
) -> Option<Quad> {
    let sheet = screen.sheet;
    let a = sheet.world_to_image(point[0], point[1]);
    let b = sheet.world_to_image(point[0] + direction[0], point[1] + direction[1]);
    let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    let len = dx.phypot(dy);
    if !(len.is_finite() && len > 0.0) {
        return None;
    }
    let [ux, uy] = [dx / len, dy / len];
    let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
    for (p, q) in [(-ux, a[0]), (ux, iw - a[0]), (-uy, a[1]), (uy, ih - a[1])] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
        }
    }
    if t1.partial_cmp(&t0) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    line(
        screen.to_screen([a[0] + ux * t0, a[1] + uy * t0]),
        screen.to_screen([a[0] + ux * t1, a[1] + uy * t1]),
        core,
        GRID,
    )
}

/// A marker: a cross at its point and its text to the right of it (nothing of the text
/// without a font).
fn marker_quads(
    marker: &Marker,
    screen: &Screen<'_>,
    font: Option<Font<'_>>,
    size: [f64; 2],
) -> Vec<Quad> {
    let c = screen.world_to_screen(marker.at);
    if !(c[0].is_finite() && c[1].is_finite()) {
        return Vec::new();
    }
    let h = MARKER_HALF_PX;
    let mut out = Vec::new();
    for (a, b) in [
        ([c[0] - h, c[1] - h], [c[0] + h, c[1] + h]),
        ([c[0] + h, c[1] - h], [c[0] - h, c[1] + h]),
    ] {
        out.extend(line(a, b, TOOL_CORE_PX, MARKER));
    }
    if let Some(font) = font
        && let Some((width, height)) = text_box(font, size, &marker.text)
    {
        out.extend(held_view::text_quads(
            font.font,
            font.size,
            &marker.text,
            [c[0] + h + 3.0 + width * 0.5, c[1]],
            height,
            1.0,
        ));
    }
    out
}

/// The ruler from `from` to `to` (world metres): its line, a tick at each end and a shorter
/// one at the quarters, and between them the distance in metres, the bearing in degrees and
/// in mils (`1234  045  1600`), over a backing.
fn ruler_quads(
    from: [f64; 2],
    to: [f64; 2],
    screen: &Screen<'_>,
    font: Option<Font<'_>>,
    size: [f64; 2],
    out: &mut Vec<Quad>,
) {
    let a = screen.world_to_screen(from);
    let b = screen.world_to_screen(to);
    if !(a[0].is_finite() && a[1].is_finite() && b[0].is_finite() && b[1].is_finite()) {
        return;
    }
    let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    let len = dx.phypot(dy);
    out.extend(line(a, b, TOOL_CORE_PX, TOOL));
    if !(len.is_finite() && len > 0.0) {
        return;
    }
    let [nx, ny] = [-dy / len, dx / len];
    let along = |t: f64, across: f64| [a[0] + dx * t + nx * across, a[1] + dy * t + ny * across];
    for (t, half) in [(0.0, 5.0), (0.25, 3.0), (0.5, 3.0), (0.75, 3.0), (1.0, 5.0)] {
        out.extend(line(along(t, -half), along(t, half), TOOL_CORE_PX, TOOL));
    }
    let (degrees, mils) = bearing(from, to);
    let mil_suffix = if font.is_some_and(|f| " mil".chars().all(|c| f.font.chars.contains(c))) {
        " mil"
    } else {
        ""
    };
    let text = format!(
        "{:.0}  {:03.0}  {:04.0}{mil_suffix}",
        distance_m(from, to),
        degrees,
        mils
    );
    let middle = along(0.5, 0.0);
    readout(
        font,
        size,
        &text,
        [middle[0], middle[1] - TOOL_CORE_PX - 14.0],
        out,
    );
}

/// The protractor: a ring with a tick every 15 degrees (longer every 45, longest at the
/// cardinal points, the first pointing at the world's north on the sheet), its centre, its
/// arm once it points, and at the arm's end the bearing in degrees and in mils.
fn protractor_quads(
    protractor: Protractor,
    screen: &Screen<'_>,
    font: Option<Font<'_>>,
    size: [f64; 2],
    out: &mut Vec<Quad>,
) {
    let c = screen.world_to_screen(protractor.centre_m);
    if !(c[0].is_finite() && c[1].is_finite()) {
        return;
    }
    let (east, north) = screen.axes();
    let at = |degrees: f64, radius: f64| {
        let (sin, cos) = deg_to_rad(degrees).psin_cos();
        [
            c[0] + radius * (cos * east[0] + sin * north[0]),
            c[1] + radius * (cos * east[1] + sin * north[1]),
        ]
    };
    let ring: Vec<[f64; 2]> = (0..=RING_SEGMENTS)
        .map(|i| at(i as f64 / RING_SEGMENTS as f64 * 360.0, RING_PX))
        .collect();
    out.extend(polyline(&ring, TOOL_CORE_PX, TOOL));
    for degrees in (0..360).step_by(15) {
        let tick = match degrees {
            0 => 20.0,
            d if d % 90 == 0 => 16.0,
            d if d % 45 == 0 => 12.0,
            _ => 7.0,
        };
        out.extend(line(
            at(degrees as f64, RING_PX),
            at(degrees as f64, RING_PX - tick),
            TOOL_CORE_PX,
            TOOL,
        ));
    }
    out.extend(line(
        [c[0] - 3.0, c[1]],
        [c[0] + 3.0, c[1]],
        TOOL_CORE_PX,
        TOOL,
    ));
    out.extend(line(
        [c[0], c[1] - 3.0],
        [c[0], c[1] + 3.0],
        TOOL_CORE_PX,
        TOOL,
    ));
    if let Some(arm) = protractor.arm_m {
        let e = screen.world_to_screen(arm);
        out.extend(line(c, e, TOOL_CORE_PX, TOOL));
        let (degrees, mils) = bearing(protractor.centre_m, arm);
        let degree = if font.is_some_and(|f| f.font.chars.contains('°')) {
            "°"
        } else {
            ""
        };
        let mil_suffix = if font.is_some_and(|f| " mil".chars().all(|c| f.font.chars.contains(c))) {
            " mil"
        } else {
            ""
        };
        let text = format!("{degrees:03.0}{degree} {mils:04.0}{mil_suffix}");
        readout(font, size, &text, [e[0] + 4.0, e[1] - 18.0], out);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn grid_quads_stop_at_a_concave_body_including_feather_and_reference() {
        let mut data = serde_json::to_value(a_sheet()).unwrap();
        data["body"] = serde_json::json!([
            [20, 20],
            [130, 20],
            [130, 65],
            [65, 65],
            [65, 110],
            [20, 110]
        ]);
        data["font"] = serde_json::json!({"image": "ui/digits.png", "chars": "0123456789"});
        let sheet = Arc::new(serde_json::from_value(data).unwrap());
        let screen = Screen::new(&sheet, MapView::WHOLE, SIZE, Some(PIXELS));
        let original = grid(
            &screen,
            f64::from(PIXELS.0),
            f64::from(PIXELS.1),
            MAX_GRID_QUADS,
        );
        assert!(original.iter().flat_map(|quad| quad.corners).any(|p| {
            let [x, y] = screen.to_image(p);
            !(20.0..=130.0).contains(&x) || !(20.0..=110.0).contains(&y)
        }));

        let [x, bottom] = screen.to_screen([88.0, 65.0]);
        let mut frame = MapFrame::new(Arc::clone(&sheet));
        frame.cursor_px = Some([x, bottom - READOUT_MARGIN_PX - 2.0]);
        let (draws, problems) = quads(&frame, SIZE, &mut sizes);
        assert!(problems.is_empty(), "{problems:?}");
        let mut clipped_ink = 0;
        let mut clipped_glyphs = 0;
        for quad in draws {
            let glyph = quad.image == "ui/digits.png";
            let ink = quad.image == LINE && quad.alpha == GRID[3];
            if !(ink || glyph) {
                continue;
            }
            clipped_ink += usize::from(ink);
            clipped_glyphs += usize::from(glyph);
            for p in quad.corners.map(|point| screen.to_image(point)) {
                let [x, y] = p;
                let tolerance = 1e-10;
                assert!((20.0 - tolerance..=130.0 + tolerance).contains(&x), "{p:?}");
                assert!((20.0 - tolerance..=110.0 + tolerance).contains(&y), "{p:?}");
                assert!(x <= 65.0 + tolerance || y <= 65.0 + tolerance, "{p:?}");
            }
        }
        assert!(clipped_ink > 0);
        assert!(clipped_glyphs > 0);
    }

    #[test]
    fn sheet_zoom_cap_is_in_screen_pixels_per_metre() {
        let mut sheet = a_sheet();
        sheet.max_zoom_px_per_m = Some(0.1);
        let cap = max_zoom(&sheet);
        let whole = resolve(&sheet, MapView::WHOLE, SIZE, Some(PIXELS));
        let large = resolve(
            &sheet,
            MapView::at([500.0, 375.0], 10.0),
            SIZE,
            Some(PIXELS),
        );
        assert!(fit_zoom(SIZE, Some(PIXELS)) > cap);
        assert!((sheet_scale(&sheet) * large.zoom - 0.1).abs() < 1e-12);
        assert_eq!(whole.zoom, large.zoom);
        let at_max = zoomed(
            &sheet,
            large,
            large.zoom,
            [25.0, 30.0],
            SIZE,
            large.zoom * ZOOM_STEP,
        );
        assert_eq!(at_max, large);

        sheet.max_zoom_px_per_m = None;
        let tiny = resolve(&sheet, MapView::WHOLE, SIZE, Some((4, 3)));
        assert!(tiny.zoom > ZOOM_MAX);
        assert_eq!(tiny.zoom, fit_zoom(SIZE, Some((4, 3))));
    }

    use super::*;
    use gamecraft_world::held_view::HeldView;

    #[test]
    fn sheet_font_writes_a_reference_without_a_carried_font() {
        let mut value = serde_json::to_value(a_sheet()).unwrap();
        value["font"] = serde_json::json!({"image": "ui/digits.png", "chars": "0123456789"});
        let sheet: MapSheet = serde_json::from_value(value).unwrap();
        let mut frame = MapFrame::new(Arc::new(sheet));
        frame.cursor_px = Some([240.0, 180.0]);
        let (with_font, _) = quads(&frame, SIZE, &mut sizes);
        assert!(with_font.iter().any(|q| q.image == "ui/digits.png"));
        frame.sheet = Arc::new(a_sheet());
        let (without_font, _) = quads(&frame, SIZE, &mut sizes);
        assert!(!without_font.iter().any(|q| q.image == "ui/digits.png"));
    }

    #[test]
    fn protractor_uses_degree_and_mil_glyphs_when_available() {
        let sheet = a_sheet();
        let screen = Screen::new(&sheet, MapView::WHOLE, SIZE, Some(PIXELS));
        let font = BitmapFont {
            image: "ui/font.png".into(),
            chars: "0123456789 °mil".into(),
            height: 0.05,
        };
        let font_view = Font {
            font: &font,
            size: (150, 10),
        };
        let mut out = Vec::new();
        let arm = [600.0, 375.0];
        protractor_quads(
            Protractor {
                centre_m: [500.0, 375.0],
                arm_m: Some(arm),
            },
            &screen,
            Some(font_view),
            SIZE,
            &mut out,
        );
        let e = screen.world_to_screen(arm);
        let expected = held_view::text_quads(
            &font,
            (150, 10),
            "090° 1600 mil",
            [e[0] + 4.0, e[1] - 18.0],
            font.height * SIZE[1],
            1.0,
        );
        assert_eq!(&out[out.len() - expected.len()..], expected.as_slice());
    }

    fn close(actual: [f64; 2], expected: [f64; 2]) {
        assert!(
            (actual[0] - expected[0]).abs() < 1e-9 && (actual[1] - expected[1]).abs() < 1e-9,
            "{actual:?} != {expected:?}"
        );
    }

    /// A sheet 200 x 150 pixels over a world 1000 m wide and 750 m deep, north up: two
    /// pixels every ten metres (0.2 a metre), its origin at the south-west corner.
    fn a_sheet() -> MapSheet {
        serde_json::from_value(serde_json::json!({
            "name": "sheet", "image": "maps/sheet.png",
            "world_to_image": {"a": [0, 750], "a_px": [0, 150], "b": [1000, 750], "b_px": [200, 150]},
            "grid": {"origin_m": [0, 750], "square_m": 200, "figures": 6}
        }))
        .unwrap()
    }

    const SIZE: [f64; 2] = [480.0, 360.0];
    const PIXELS: (u32, u32) = (200, 150);

    fn sizes(image: &str) -> Option<(u32, u32)> {
        match image {
            "maps/sheet.png" => Some(PIXELS),
            "ui/digits.png" => Some((100, 10)),
            "ui/card.png" => Some((64, 64)),
            _ => None,
        }
    }

    #[test]
    fn the_whole_sheet_fits_and_the_view_is_kept_on_the_sheet() {
        let sheet = a_sheet();
        assert!((sheet_scale(&sheet) - 0.2).abs() < 1e-12);
        let fit = fit_zoom(SIZE, Some(PIXELS));
        assert!((fit - 2.304).abs() < 1e-12);
        let whole = resolve(&sheet, MapView::WHOLE, SIZE, Some(PIXELS));
        assert!((whole.zoom - fit).abs() < 1e-12, "{}", whole.zoom);
        // From its middle: the world point under the middle of the picture.
        let screen = Screen::new(&sheet, whole, SIZE, Some(PIXELS));
        close(screen.screen_to_world([240.0, 180.0]), [500.0, 375.0]);
        // A zoom is never under the fit nor over ZOOM_MAX.
        let view = MapView::at([500.0, 375.0], 0.5);
        assert!((resolve(&sheet, view, SIZE, Some(PIXELS)).zoom - fit).abs() < 1e-12);
        assert!(
            (resolve(
                &sheet,
                MapView::at([500.0, 375.0], 99.0),
                SIZE,
                Some(PIXELS)
            )
            .zoom
                - ZOOM_MAX)
                .abs()
                < 1e-12
        );
        // The middle of the picture never leaves the sheet: at zoom 4 the picture shows 120
        // x 90 pixels of the image, so the middle stays between 60 and 140 across.
        let view = MapView::at([-5000.0, 90000.0], 4.0);
        let kept = resolve(&sheet, view, SIZE, Some(PIXELS));
        let [cu, cv] = sheet.world_to_image(kept.centre_m[0], kept.centre_m[1]);
        assert!(
            (cu - 60.0).abs() < 1e-9 && (cv - 105.0).abs() < 1e-9,
            "{kept:?}"
        );
        // A sheet that fits whole in a direction is centred on it.
        let wide = resolve(
            &sheet,
            MapView::at([0.0, 0.0], fit),
            [960.0, 200.0],
            Some(PIXELS),
        );
        let [cu, cv] = sheet.world_to_image(wide.centre_m[0], wide.centre_m[1]);
        assert!((cu - 100.0).abs() < 1e-9, "whole across: {cu}");
        let half = 100.0 / fit;
        assert!(
            cv >= 75.0 - half - 1e-9 && cv <= 75.0 + half + 1e-9,
            "but not down: {cv}"
        );
        // Without the image's pixels the view stands as given, its zoom made positive.
        let plain = resolve(&sheet, MapView::at([1.0, 2.0], f64::NAN), SIZE, None);
        assert_eq!(plain, MapView::at([1.0, 2.0], 1.0));
    }

    #[test]
    fn a_world_point_lands_where_the_transform_says_and_back() {
        let sheet = a_sheet();
        // Three times the sheet's scale is above the fit (2.304), so it stands.
        let screen = Screen::new(&sheet, MapView::at([500.0, 375.0], 3.0), SIZE, Some(PIXELS));
        assert_eq!(screen.zoom(), 3.0);
        close(screen.world_to_screen([500.0, 375.0]), [240.0, 180.0]);
        close(screen.world_to_screen([250.0, 187.5]), [90.0, 67.5]);
        close(screen.world_to_screen([750.0, 562.5]), [390.0, 292.5]);
        close(screen.screen_to_world([240.0, 180.0]), [500.0, 375.0]);
        let back = screen.screen_to_world(screen.world_to_screen([123.0, 456.0]));
        close(back, [123.0, 456.0]);
        assert!((screen.metres_per_px() - 1.0 / 0.6).abs() < 1e-9);
        assert!(screen.on_sheet([240.0, 180.0]) && screen.on_sheet([390.0, 180.0]));
        assert!(!screen.on_sheet([239.0, 406.0]) && !screen.on_sheet([240.0, 406.0]));
        assert_eq!(screen.view(), MapView::at([500.0, 375.0], 3.0));
        // The same sheet turned 90 degrees clockwise on its image (east is down the image):
        // the world's east points down the picture, its north to the right.
        let turned: MapSheet = serde_json::from_value(serde_json::json!({
            "name": "sheet", "image": "maps/sheet.png",
            "world_to_image": {"a": [0, 750], "a_px": [0, 0], "b": [1000, 750], "b_px": [0, 200]},
            "grid": {"origin_m": [0, 750], "square_m": 200, "figures": 6}
        }))
        .unwrap();
        let screen = Screen::new(&turned, MapView::WHOLE, SIZE, Some(PIXELS));
        let (east, north) = screen.axes();
        close(east, [0.0, 1.0]);
        close(north, [1.0, 0.0]);
        let a = screen.world_to_screen([0.0, 750.0]);
        let b = screen.world_to_screen([1000.0, 750.0]);
        assert!(b[1] > a[1] && (b[0] - a[0]).abs() < 1e-9, "{a:?} {b:?}");
    }

    #[test]
    fn panning_moves_the_paper_and_zooming_keeps_the_point_under_the_cursor() {
        let sheet = a_sheet();
        let view = MapView::at([500.0, 375.0], 3.0);
        let screen = Screen::new(&sheet, view, SIZE, Some(PIXELS));
        // A drag of 30 pixels right and 20 up: the paper follows, so the middle shows what
        // was 30 pixels left and 20 down.
        let panned_to = panned(&sheet, view, [30.0, -20.0], 3.0);
        assert_eq!(panned_to.zoom, 3.0);
        close(panned_to.centre_m, screen.screen_to_world([210.0, 200.0]));
        // Zooming about the cursor keeps the world point under it.
        let zoomed_to = zoomed(&sheet, view, 3.0, [100.0, 90.0], SIZE, 6.0);
        let after = Screen::new(&sheet, zoomed_to, SIZE, Some(PIXELS));
        close(
            after.screen_to_world([100.0, 90.0]),
            screen.screen_to_world([100.0, 90.0]),
        );
        assert_eq!(zoomed_to.zoom, 6.0);
        // Nothing moves for a centre that is not a number.
        let nowhere = MapView::at([f64::NAN, 0.0], 3.0);
        let still = panned(&sheet, nowhere, [10.0, 10.0], 3.0);
        assert_eq!(
            (still.zoom, still.centre_m[0].is_nan(), still.centre_m[1]),
            (3.0, true, 0.0)
        );
        assert!(zoomed(&sheet, nowhere, 3.0, [10.0, 10.0], SIZE, 6.0).centre_m[0].is_nan());
    }

    #[test]
    fn the_grid_is_clipped_to_the_sheet_and_stepped_past_its_cap() {
        let sheet = a_sheet();
        let screen = Screen::new(&sheet, MapView::WHOLE, SIZE, Some(PIXELS));
        // Lines every 200 m over 1000 x 750 m: 6 easting lines (0 to 1000) and 4 northing
        // lines (750 down to 150): ten, all of the line profile.
        let quads = grid(&screen, 200.0, 150.0, MAX_GRID_QUADS);
        assert_eq!(quads.len(), 10, "{:?}", quads.len());
        assert!(quads.iter().all(|q| q.image == LINE));
        // The easting line of 200 m is at u = 40 pixels of the image: on the picture at
        // 240 + (40 - 100) x 2.304 = 101.76, from the top of the sheet to its bottom.
        let easting = quads
            .iter()
            .find(|q| {
                ((q.corners[0][0] + q.corners[3][0]) * 0.5 - 101.76).abs() < 1e-9
                    && (q.corners[0][0] - q.corners[3][0]).abs() < 4.0
            })
            .expect("the line of 200 m");
        assert!((easting.corners[0][1] - 7.2).abs() < 1e-9, "{easting:?}");
        assert!((easting.corners[1][1] - 352.8).abs() < 1e-9, "{easting:?}");
        // A square of 100 m: 11 + 8 lines, all drawn (under the cap).
        let mut fine = a_sheet();
        fine.grid.square_m = 100.0;
        assert_eq!(grid(&screen, 200.0, 150.0, MAX_GRID_QUADS).len(), 10);
        let fine_screen = Screen::new(&fine, MapView::WHOLE, SIZE, Some(PIXELS));
        assert_eq!(
            grid(&fine_screen, 200.0, 150.0, MAX_GRID_QUADS).len(),
            11 + 8
        );
        // A square of 10 cm: 10001 x 7501 lines, so every 43rd is drawn, and never more
        // than the cap allows.
        let mut absurd = a_sheet();
        absurd.grid.square_m = 0.1;
        let absurd_screen = Screen::new(&absurd, MapView::WHOLE, SIZE, Some(PIXELS));
        let stepped = grid(&absurd_screen, 200.0, 150.0, MAX_GRID_QUADS);
        assert!(
            stepped.len() > MAX_GRID_QUADS / 2 && stepped.len() <= MAX_GRID_QUADS + 2,
            "{}",
            stepped.len()
        );
        // A grid that is not one draws nothing.
        let mut broken = a_sheet();
        broken.grid.square_m = f64::NAN;
        let broken_screen = Screen::new(&broken, MapView::WHOLE, SIZE, Some(PIXELS));
        assert!(grid(&broken_screen, 200.0, 150.0, MAX_GRID_QUADS).is_empty());
    }

    fn font() -> Arc<BitmapFont> {
        Arc::new(
            serde_json::from_value(serde_json::json!({
                "image": "ui/digits.png", "chars": "0123456789", "height": 0.05
            }))
            .unwrap(),
        )
    }

    fn compass() -> CompassOnSheet {
        CompassOnSheet {
            view: Arc::new(
                serde_json::from_value::<HeldView>(serde_json::json!({
                    "zoom": 1,
                    "needle": {"image": "ui/card.png", "centre": [0.5, 0.7], "radius": 0.4,
                               "turns_with": "heading"},
                    "readouts": [{"value": "heading_deg", "at": [0.5, 0.9], "format": "000"}],
                    "font": {"image": "ui/digits.png", "chars": "0123456789", "height": 0.05}
                }))
                .unwrap(),
            ),
            card_deg: 270.0,
            values: Values::of_yaw(270.0, [500.0, 0.0, 375.0]),
            at_m: [750.0, 562.5],
        }
    }

    #[test]
    fn a_frame_lays_the_sheet_the_notes_the_tools_and_the_readouts() {
        let sheet = a_sheet();
        let mut frame = MapFrame::new(Arc::new(sheet.clone()));
        frame.view = MapView::at([500.0, 375.0], 3.0);
        frame.font = Some(font());
        let compass = compass();
        frame.compass = Some(compass.clone());
        let mut notes = MapNotes::new();
        notes.strokes.push(gamecraft_project::Stroke {
            points: vec![[250.0, 187.5], [260.0, 190.0], [270.0, 185.0]],
        });
        notes.markers.push(Marker {
            at: [250.0, 187.5],
            text: "bridge".into(),
        });
        frame.notes = Arc::new(notes);
        frame.stroke_in_hand = Some(vec![[0.0, 0.0], [100.0, 0.0]]);
        frame.marker_in_hand = Some(Marker {
            at: [500.0, 750.0],
            text: "ab".into(),
        });
        frame.ruler_m = Some([[500.0, 375.0], [500.0, 0.0]]);
        frame.protractor = Some(Protractor {
            centre_m: [250.0, 562.5],
            arm_m: Some([500.0, 562.5]),
        });
        frame.cursor_px = Some([240.0, 180.0]);
        let (out, problems) = quads(&frame, SIZE, &mut sizes);
        assert!(problems.is_empty(), "{problems:?}");
        // The table first, then the paper where the view puts it.
        assert_eq!(out[0].image, WHITE);
        assert_eq!(out[0].tint, BACKGROUND);
        assert_eq!(out[0].corners[2], SIZE);
        let paper = &out[1];
        assert_eq!(paper.image, "maps/sheet.png");
        assert_eq!(paper.tint, Quad::AS_IS);
        for (corner, want) in paper.corners.iter().zip([
            [-60.0, -45.0],
            [540.0, -45.0],
            [540.0, 405.0],
            [-60.0, 405.0],
        ]) {
            close(*corner, want);
        }
        assert_eq!(paper.uv, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        let of = |image: &str| out.iter().filter(|q| q.image == image).count();
        // The grid: 10 lines; the stroke kept, 2 segments; the stroke in hand, 1; the
        // markers' crosses, 2 each; the ruler, 1 line and 5 ticks; the protractor, 72 ring
        // segments and 24 ticks and 2 for its centre and its arm; the cursor, 4. The digits
        // of the font: "bridge" and "ab" have none (a digits font), the ruler's
        // "375  000  0000" has 10, the protractor's "090 1600" 7, the compass's readout 3,
        // the cursor's grid reference "005003" 6.
        assert_eq!(
            of(LINE),
            10 + 2 + 1 + 2 + 2 + 6 + 72 + 24 + 2 + 1 + 4,
            "{}",
            of(LINE)
        );
        assert_eq!(
            of("ui/digits.png"),
            10 + 7 + 3 + 6,
            "{}",
            of("ui/digits.png")
        );
        // The readouts' backings: the ruler's, the protractor's and the cursor's.
        assert_eq!(out.iter().filter(|q| q.image == WHITE).count(), 4);
        assert_eq!(of("ui/card.png"), 1);
        // The compass's card: its middle where the player laid it (image 150, 112.5 -> 390,
        // 292.5) although the pack puts it low on the raised view, a radius of
        // 0.4 x 360 x 0.35 = 50.4 pixels.
        let card = out.iter().find(|q| q.image == "ui/card.png").unwrap();
        let middle = [
            (card.corners[0][0] + card.corners[2][0]) * 0.5,
            (card.corners[0][1] + card.corners[2][1]) * 0.5,
        ];
        close(middle, [390.0, 292.5]);
        let across = (card.corners[1][0] - card.corners[0][0])
            .hypot(card.corners[1][1] - card.corners[0][1]);
        assert!((across - 100.8).abs() < 1e-9, "{across}");
        let (laid, radius) = frame.compass_card_px(SIZE, Some(PIXELS)).unwrap();
        close(laid, [390.0, 292.5]);
        assert!((radius - 50.4).abs() < 1e-9);
        // The cursor's grid reference "005003" bottom left: six digits 18 tall (0.05 x 360)
        // and as wide (square cells), from x = 10, centred in y 10 above the bottom.
        let digits: Vec<&Quad> = out
            .iter()
            .filter(|q| q.image == "ui/digits.png" && q.uv[0][1] == 0.0)
            .collect();
        let reference = digits
            .iter()
            .find(|q| (q.corners[0][0] - 10.0).abs() < 1e-9)
            .expect("the reference's first digit at the margin");
        close(reference.corners[0], [10.0, 360.0 - 10.0 - 18.0]);
        assert_eq!(
            reference.uv,
            [[0.0, 0.0], [0.1, 0.0], [0.1, 1.0], [0.0, 1.0]],
            "a zero: the reference is 005003 (five squares east, three north)"
        );
        // Nothing written without a font: the digits, the backings and the card's readout
        // go, the lines stay.
        let mut mute = frame.clone();
        mute.font = None;
        let compass = mute.compass.as_mut().unwrap();
        let plain = HeldView {
            font: None,
            readouts: Vec::new(),
            ..HeldView::clone(&compass.view)
        };
        compass.view = Arc::new(plain);
        let (mute_out, _) = quads(&mute, SIZE, &mut sizes);
        assert_eq!(
            mute_out
                .iter()
                .filter(|q| q.image == "ui/digits.png")
                .count(),
            0
        );
        assert_eq!(mute_out.iter().filter(|q| q.image == WHITE).count(), 1);
        // The sheet's image not handed over: the table alone, and a problem naming it.
        let (missing, problems) = quads(&frame, SIZE, &mut |_: &str| None);
        assert_eq!(missing.len(), 1);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("maps/sheet.png"), "{problems:?}");
        // Nothing at all on a picture of no size.
        assert!(quads(&frame, [0.0, 360.0], &mut sizes).0.is_empty());
    }

    #[test]
    fn the_tools_cycle_and_are_named() {
        let mut tool = Tool::None;
        for next in [
            Tool::Ruler,
            Tool::Protractor,
            Tool::Pencil,
            Tool::Marker,
            Tool::None,
        ] {
            tool = tool.next();
            assert_eq!(tool, next);
        }
        assert_eq!(
            Tool::ALL.map(Tool::name),
            ["none", "ruler", "protractor", "pencil", "marker"]
        );
    }
}
