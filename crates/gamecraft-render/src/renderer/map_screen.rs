//! The map screen over the frames of a window and over pictures (`docs/design/map.md`):
//! what is shown ([`WorldRenderer::set_map`]), the sheet's images on their way to the GPU
//! ([`crate::map_images`]), and the quads kept from one frame to the next: the paper with its
//! features and grid while the view stands still, the notes and tools over it while they do.

use super::WorldRenderer;
use crate::map::{Images, Kept, MapCounts, MapFrame, check_symbol_dimensions, outside, tool_quads};
use crate::map_images::{MapImages, Pace, Target};
use crate::model;
use crate::sprites::{self, Batch, Laying};
use gamecraft_project::MapSheet;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// What the renderer has of the map screen.
#[derive(Default)]
pub(super) struct MapScreen {
    /// What to draw over every live frame and picture.
    pub(super) frame: Option<MapFrame>,
    /// What could not be drawn of the map in the last frame, one sentence per problem.
    pub(super) problems: Vec<String>,
    /// What the headers of the symbols say, before any is decoded.
    symbol_headers: BTreeMap<String, Result<(), String>>,
    images: MapImages,
    /// The sheet a game will open, and the files it was last looked up in.
    expected: Option<(String, u64)>,
    kept: Kept,
    /// Every image a kept quad shows or wanted to: a new file under one of these paths lets
    /// go of what is kept.
    asked: BTreeSet<String>,
    paper: Option<Laid>,
    tools: Option<Laid>,
    /// Quads of the notes and tools worked out since it was made.
    tools_built: u64,
    quads_drawn: u64,
}

/// Quads on the GPU, and what they were laid for.
struct Laid {
    frame: MapFrame,
    size: (u32, u32),
    /// Which of the sheet's images were there ([`MapImages::revision`]).
    images: u64,
    batch: Arc<Batch>,
    problems: Vec<String>,
}

impl Laid {
    /// Whether the paper of `frame` is the one that was laid.
    fn is_paper_of(&self, frame: &MapFrame, size: (u32, u32), images: u64) -> bool {
        self.size == size
            && self.images == images
            && Arc::ptr_eq(&self.frame.sheet, &frame.sheet)
            && same_view(&self.frame, frame)
    }

    /// Whether the notes and tools of `frame`, on the same paper, are those that were laid.
    fn is_tools_of(&self, frame: &MapFrame) -> bool {
        // Named one by one, so that a new field of the frame is not forgotten here.
        let MapFrame {
            sheet: _,
            view: _,
            cursor_px,
            notes,
            stroke_in_hand,
            marker_in_hand,
            ruler_m,
            protractor,
            font,
            compass,
        } = &self.frame;
        *cursor_px == frame.cursor_px
            && *ruler_m == frame.ruler_m
            && *protractor == frame.protractor
            && *marker_in_hand == frame.marker_in_hand
            && *font == frame.font
            && *compass == frame.compass
            && *stroke_in_hand == frame.stroke_in_hand
            && *notes == frame.notes
    }
}

/// Whether two frames ask for the same view, by their bits: the view of a whole sheet is made
/// of what is not a number.
fn same_view(a: &MapFrame, b: &MapFrame) -> bool {
    let bits = |frame: &MapFrame| {
        let [x, z] = frame.view.centre_m;
        [x, z, frame.view.zoom].map(f64::to_bits)
    };
    bits(a) == bits(b)
}

impl WorldRenderer {
    /// What to draw of the map screen (`docs/design/map.md`) over every live frame
    /// ([`WorldRenderer::draw`]) and every picture ([`WorldRenderer::render`]) from now on, or
    /// `None` to draw nothing: the pack's sheet, its grid, the notes drawn in private, the
    /// tools, the compass laid on it and the cursor's grid reference ([`crate::map`]), after
    /// the world and after the held view (the window drops the held view when the map opens).
    /// An image whose file was not handed over ([`WorldRenderer::provide_asset`]) is not
    /// drawn and is a problem of the frames ([`WorldRenderer::map_problem`]).
    ///
    /// A live frame does not wait for the sheet: until its image is read and uploaded, a
    /// portion a frame, the map is drawn on paper of one colour. A picture waits.
    pub fn set_map(&mut self, frame: Option<MapFrame>) {
        self.map.frame = frame;
    }

    /// The sheet a game opens when its player asks for the map: its images are read and
    /// uploaded from now on, along with the frames ([`WorldRenderer::draw`]) and those of the
    /// loading screen ([`WorldRenderer::draw_loading`]), so that the map opens with its sheet.
    /// The images of a sheet that is neither this one nor shown are let go. Costs nothing
    /// while neither the sheet nor the files handed over change.
    pub fn expect_map(&mut self, sheet: Option<&MapSheet>) {
        let known = match (&self.map.expected, sheet) {
            (Some((name, at)), Some(sheet)) => *name == sheet.name && *at == self.assets_revision,
            (None, None) => true,
            _ => false,
        };
        if known {
            return;
        }
        self.map.expected = sheet.map(|sheet| (sheet.name.clone(), self.assets_revision));
        let shown = self.map.frame.as_ref().map(|frame| frame.sheet.clone());
        let wanted: BTreeSet<&str> = [sheet, shown.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(|sheet| sheet.image.as_ref())
            .flat_map(|image| image.paths().map(|(_, path)| path))
            .collect();
        self.map.images.keep(|path| wanted.contains(path));
        for path in wanted {
            self.map.images.ask(path, &self.asset_files);
        }
    }

    /// What could not be drawn of the map in the last frame, as a sentence; `None` when
    /// everything was, or nothing was to be drawn.
    pub fn map_problem(&self) -> Option<&str> {
        self.map.problems.first().map(String::as_str)
    }

    /// What the map screen built, drew and uploaded, for `view.stats` and for tests.
    pub fn map_counts(&self) -> MapCounts {
        MapCounts {
            quads_built: self.map.kept.built().saturating_add(self.map.tools_built),
            quads_drawn: self.map.quads_drawn,
            sheet_bytes: self.map.images.uploaded_bytes(),
        }
    }

    /// How many images of maps' sheets are on the GPU, and how many are on their way there.
    pub fn map_images(&self) -> (u64, u64) {
        self.map.images.progress()
    }

    /// The pixels of an image of a map's sheet, from the header of its file
    /// ([`WorldRenderer::provide_asset`]): the window asks for them before it lays the map out
    /// for a frame, which can be before the image is read. `None` when the file was not handed
    /// over or is not an image, or once it turned out to be a broken one
    /// ([`WorldRenderer::map_problem`] says which once the map was drawn).
    pub fn image_size(&mut self, image: &str) -> Option<(u32, u32)> {
        self.map.images.size_of(image, &self.asset_files)
    }

    /// `path` has another file now.
    pub(super) fn forget_map_file(&mut self, path: &str) {
        self.map.images.forget(path);
        self.map.symbol_headers.remove(path);
        if self.map.asked.contains(path) {
            self.map.asked.clear();
            self.map.kept.clear();
            self.map.paper = None;
            self.map.tools = None;
        }
    }

    /// Takes the sheets' images further ([`MapImages::advance`]).
    pub(super) fn advance_map(&mut self, pace: Pace) {
        if let Some(image) = self.map.frame.as_ref().and_then(|f| f.sheet.image.as_ref()) {
            for (_, path) in image.paths() {
                self.map.images.ask(path, &self.asset_files);
            }
        }
        self.map.images.advance(
            pace,
            &self.asset_files,
            &Target {
                device: &self.device,
                queue: &self.queue,
                sprites: &self.sprites,
            },
        );
    }

    /// The map on a picture of `width` x `height` pixels, in the order to draw it; what of it
    /// cannot be drawn is told ([`WorldRenderer::map_problem`]).
    pub(super) fn map_on(&mut self, width: u32, height: u32) -> Vec<Arc<Batch>> {
        self.map.problems.clear();
        self.map.quads_drawn = 0;
        let Some(frame) = self.map.frame.take() else {
            return Vec::new();
        };
        let size = (width.max(1), height.max(1));
        let images = self.map.images.revision();
        let paper_stands = self
            .map
            .paper
            .as_ref()
            .is_some_and(|laid| laid.is_paper_of(&frame, size, images));
        if !paper_stands {
            self.lay_map(&frame, size, true);
        } else if !self
            .map
            .tools
            .as_ref()
            .is_some_and(|laid| laid.is_tools_of(&frame))
        {
            self.lay_map(&frame, size, false);
        }
        self.map.frame = Some(frame);
        let mut batches = Vec::new();
        for laid in [&self.map.paper, &self.map.tools].into_iter().flatten() {
            self.map.quads_drawn += laid.batch.quads();
            self.map.problems.extend(laid.problems.iter().cloned());
            batches.push(laid.batch.clone());
        }
        batches
    }

    /// Lays the notes and tools of `frame`, and before them its paper where that does not
    /// stand (`paper`).
    fn lay_map(&mut self, frame: &MapFrame, size: (u32, u32), paper: bool) {
        let on = [f64::from(size.0), f64::from(size.1)];
        let files = &self.asset_files;
        let map = &mut self.map;
        let images = &map.images;
        let textures = &mut self.sprite_textures;
        let decoded = &mut self.images_ahead;
        let headers = &mut map.symbol_headers;
        let asked = RefCell::new(std::mem::take(&mut map.asked));
        let mut size_of = |path: &str| {
            asked.borrow_mut().insert(path.to_string());
            match images.known_size(path) {
                Some(known) => known,
                None => textures.size_of(path, files, decoded),
            }
        };
        let mut check_symbol = |path: &str| {
            asked.borrow_mut().insert(path.to_string());
            if let Some(result) = headers.get(path) {
                return result.clone();
            }
            let bytes = files
                .get(path)
                .ok_or("its file was not handed to the renderer")?;
            let result = model::image_dimensions(bytes).and_then(check_symbol_dimensions);
            headers.insert(path.to_string(), result.clone());
            result
        };
        let mut problems = Vec::new();
        let mut papers = Laying::default();
        let mut tools = Laying::default();
        // Where the paper stands its screen is worked out from what is kept: nothing is laid.
        let screen = if paper {
            map.kept.paper(
                frame,
                on,
                &mut Images {
                    size_of: &mut size_of,
                    check_symbol: &mut check_symbol,
                    there: &|path| images.there(path).is_some(),
                },
                &mut problems,
                &mut |quad, corners| {
                    if !outside(corners, on) {
                        let sprite = sprites::sprite_at(quad, corners, size.0, size.1);
                        papers.lay(&quad.image, quad.sampling, &sprite);
                    }
                },
            )
        } else {
            map.kept.screen(frame, on)
        };
        if let Some(screen) = &screen {
            let body = map.kept.body_on(screen);
            let quads = tool_quads(frame, screen, body.as_deref(), &mut size_of);
            map.tools_built += quads.len() as u64;
            for quad in quads.iter().filter(|quad| !outside(quad.corners, on)) {
                let sprite = sprites::sprite_of(quad, size.0, size.1);
                tools.lay(&quad.image, quad.sampling, &sprite);
            }
        }
        let (device, queue, sprites) = (&self.device, &self.queue, &self.sprites);
        let mut asked = asked.into_inner();
        let mut laid = |laying: Laying, mut problems: Vec<String>| {
            let mut unreadable = None;
            let batch = laying.batch(device, &mut |path, sampling| {
                if let Some(group) = images.there(path) {
                    return Some(group.clone());
                }
                asked.insert(path.to_string());
                if textures.size_of(path, files, decoded).is_none() {
                    unreadable = unreadable.take().or_else(|| textures.problem(path));
                    return None;
                }
                textures.bind_group(device, queue, sprites, path, sampling)
            });
            problems.extend(unreadable);
            Some(Laid {
                frame: frame.clone(),
                size,
                images: images.revision(),
                batch: Arc::new(batch),
                problems,
            })
        };
        if paper {
            map.paper = laid(papers, problems);
        }
        map.tools = laid(tools, Vec::new());
        map.asked = asked;
    }
}
